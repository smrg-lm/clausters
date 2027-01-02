# Plan — High-level clients for Clausters, with a shared native Rust core: the closed tracks

The tracks of [`clients/python/PLAN.md`](../../../clients/python/PLAN.md) whose every milestone shipped, moved here
whole on 2026-11-12 so that the plan holds what is open. They are the record
of what each track decided and built; a track is not reopened here, and
work that changes what one built is written in the plan.

The entries of the plan's "Found by use" and "Future directions" lists that
were fixed or done are at the end of this file, each moved whole once it was
ticked.

## Milestones (client "C" track, parallel to the server "M" track)

> Markers: **✅ done** · **⏳ pending** · milestone **unmarked** = future, not started.

- ✅ **C0 — Workspace + core + FFI**: convert to a workspace; create `clausters-core` (builtins, tempoclock, rng, osc) and `clausters-ffi` (C-ABI + version); refactor the server's native ops to consume `clausters-core`. Server↔core numeric parity (bit-exact native, documented tolerance vs Faust); RT-safety intact.
- ✅ **C1 — Client scaffold + accessible core**: `pyproject.toml`, `clausters/` package, relocate transport, `_native.py` (ctypes over `clausters-ffi`). Smoke: builtin, `TempoClock`, OSC bundle, `render()`.
- ✅ **C2 — base**: `absobject`/`builtins`, `stream` (Routine/Stream with `yield`), `main`, `clock`, `netaddr`, and the swappable `_oscinterface`/`_midiinterface` targets so clock and routines emit against an interface.
- ✅ **C3 — Faust-first defs**: `signals.py` (lowercase callables mapping the Faust Signal API → JSON signal tree), `faustdef` (the three `/def_send faust` forms + controls), and the `node`/`bus`/`buffer`/`server` allocators. E2E vertical slice: `signals` → `faustdef` → `/def_send faust` → `/synth_new` → control.
- ✅ **C4 — Refactor: client/server separation** (post-C3 correction): pull communication out of `TempoClock` into `Server`. The clock keeps only timing; the `Server` owns the one **communication interface** (RT: UDP, later shm/embed; NRT: score → `render()`) and emits, reading time from the running routine's clock. A transport change is a new interface on the `Server`, never a change to clock/seq.
- ✅ **C5 — seq**: `event`, `pattern`, stream-patterns; one `Pbind`+`TempoClock`+`Server` runs RT or NRT just by changing the `Server`'s interface. Design points that hold as invariants: beats advance **only via `yield`** (the monotonic clock only computes sleeps → exact relational timing); `main.current_tt` is **thread-local** so several clocks and RT-beside-NRT coexist in one script without clobber; a selectable timebase (`MonotonicTimebase` vs `SampleClockTimebase` emitting `/sched_at`); a byte-identical score-parity golden; and `Session` as the explicit no-globals context. The C5 leftover closed the **instance-based** UGen graph (`defs/ugens.py` + `defs/synthdef.py` → `/def_send synth`), byte-identical to the internal `default`.
- ✅ **C6 — UDP sample-clock anchoring**: `defs/clocksync.py` — a `SampleClockModel` (least-squares fit over a sliding window of `/clock_query` anchors) and `UdpSampleClock` (background anchor/track), so `SampleClockTimebase` works live over UDP without shm/embed and the `Server` emits via `/sched_at` anchored to the server's clock.
- ✅ **C7 — MIDI interfaces** (re-planned → **C11**): the first sketch (MIDI 1.0 in a Python library) was poorly planned and redone as a reusable native crate for client+server (MIDI 2.0/UMP); moved out of the sequential track to C11.
- ✅ **C8 — TCP interface** (both ends): server `--tcp` accepts length-prefixed OSC (scsynth framing) multiplexed in the single-thread loop with no async runtime, `ClientId::Tcp` routing replies per connection; client `OscTCPInterface` is a UDP drop-in with reply reassembly. Timing still rides timetags/`/sched_at`, so arrival latency never affects when a scheduled command fires.
- ✅ **C9 — multi-language + close-out**: documented the cross-language architecture (`docs/clients.md` — the single C-ABI contract, the Python layers, the path to a JS client) and a commented `examples/sequencing.py` tour of the sequencing layer across the NRT/live seam. Confirms the boundary is not Python-specific.
- ✅ **C10 — Documentation and examples maintenance**: keep the mdBooks, `clients/python/README.md`, the smoke checklists and the examples current as milestones land (an ongoing duty, not a one-time task).

### The arrangement model + the multitrack editor (client arc, phased)

The recursive-granularity composition/editor track: a client-side **arrangement
model** (`clausters.form`) — elements placed in time, grouped recursively,
rendered onto the server (RT/NRT) — a GUI multitrack widget, and the bridge
between them. (*Element* is the layer's general term for its contents:
everything is an element, in one of two modes — *generated* data, or the
*generator* that renders it.) Each phase ships incrementally.

- ✅ **C23 — Automation as a control vector** (editor Fase 0 B): a break-point curve is discretized into a control buffer on the server (`/buffer_gen "env"`, reusing `clausters_core::envshape`) and read back onto a control bus by a lane synth (the new `OutCtl` UGen, symmetric to `InCtl`). Client `seq.automation.Automation` prepares the buffer without blocking the clock and `play()`s the lane + `/node_map` + free; the List↔Buffer duality of the arrangement made playable/editable, reusing the bpf editor (G21) for the curve. **`seq.automation` was removed on 2026-09-20** and what survives of this milestone is `OutCtl`, `/buffer_gen "env"` and the curve as a datum, which is `Bpf` now: see "`seq.Automation` is three things fused" in Found by use for what the class was carrying and where each half went.
- ✅ **C24 — High-level buffer I/O wrappers** (editor Fase 0 A): `Server` gains `read_buffer`/`read_into`/`write_buffer`/`zero_buffer`/`gen_buffer` (score-aware) and the synchronous `query_buffer`/`get_samples` over the existing `/buffer_*` surface — the audio-clip element (load from file, generate, query, fetch, export). No server change; buffers are loaded or generated, never push-filled.
- ✅ **C25 — Arrangement model core** (editor Fase 1A): `clausters.form` — a `Element` base carrying temporal metadata (onset/duration and the derived temporal *character*), the five primitives (`Clang`/`Sequence`/`Vector`/`Track`/`Generator`) as **thin wrappers** delegating `play(destination)` to the objects the client already has, and `Aggregate` (concrete/logical) placing elements recursively by offset with the derived temporal *relation* (successive/simultaneous/mixed). Pure and transport-agnostic; rendering onto the server/NRT is the next phase.
- ✅ **C26 — Concrete rendering** (editor Fase 1B): `clausters.form.render` — the *change of state* to sound. An `Aggregate{concrete}` is **flattened** (a tree-walk accumulating nested placement offsets into absolute beats) into a flat `Timeline` whose items follow the `play(destination)` seam; a contained event pattern is *bounced* in the same pass (reusing `Timeline.from_pattern`), a `Track` is shifted, an abstract element yields no event. `Element.render(destination, clock)` plays that timeline through a `Playhead` — RT or NRT, sample-identical, no new path. Tests: pure flatten of nested offsets, and NRT byte-equivalence to a hand-built timeline. `Aggregate{logical}` rendering, a `Vector` clip and def instancing are deferred to Fase 1C / later.
- ✅ **C27 — Logical rendering → GraphDef** (editor Fase 1C, closes Fase 1): a `Group{logical}` translates 1:1 onto a `clausters.defs.GraphDef` (the bus-wired configuration the server already expresses) — each `Generator` member becomes a wired member (its `def_name`, `controls` — numbers, an internal bus name, or `"OUT"` — and `maps` for `/node_map`), the group's `buses` the private internal buses. `Group.to_graphdef()` builds it (reusing GraphDef, not reimplementing) and `render()` sends (`/def_send graph`) and instances it (`/graph_new`) on the server. The bidirectional edit-back stays for Fase 3. Test: a two-node source→sink group yields the same GraphDef spec as the hand-built one, plus render routing.

- ✅ **C28 — The multitrack editor driver: the arrangement → GuiDef** (editor Fase 3A): `clausters.gui.editor.Editor` — the forward half of the bridge. It renders a `clausters.form` tree into the multitrack view: the root `Aggregate`'s members are the **lanes**, a lane's members its **clips** (a `Vector` names its server buffer and spans its frames; an element of clangs draws a **piano-roll**, bouncing a contained pattern in the same pass — the *change of state* made visible; a nested `Aggregate` draws as the labeled rectangle that summarizes it, until `expand`ed into lanes of its own — the arrangement's **base level** as an edit). Two decisions carry it: the dependency arrow is **gui → form** (the arrangement stays pure and transport-agnostic, as `points_to_env` moving out of `guidef` already established), and the **unit bridge lives here** — the arrangement places in beats, the view in timeline samples (a clip's body *is* audio data, so its sample 0 sits at the offset), so one beat is `sample_rate / tempo` units and a musical `quant` becomes the lane's drag grid; the arithmetic is the core's (`beats_to_secs` → `secs_to_samples`), not a second implementation. Pure and host-free: the draw is a function of the arrangement. `Aggregate.handles` exposes the stable member identities the clip registry keys on.

- ✅ **C29 — Clip edit-back onto the arrangement + re-rendering** (editor Fase 3B): the return half of the bridge — the loop *data ↔ graphic ↔ sound* closed. `Editor.apply` resolves a `/gui_event <id> "clip" <offset> <dur>` (the drag/resize payload) through the clip registry and writes it onto the arrangement with `Group.move`; `poll` drains a whole host stream into it (from the script's loop, never the clock thread). Two conversions are the substance: a clip's offset is **absolute** on the shared axis while a placement is **relative** to its group, so the position converts back through the base the clip was drawn at; and only what actually *moved* is written — a drag carries the clip's unchanged `dur` along, and snapping that to the grid would silently reshape the element. `render(destination, clock)` plays the arrangement through its own `render` (no new path) and anchors every lane's playhead to the engine clock; `rerealize()` re-schedules the edited composition from the playhead's position (honest semantics: *re-schedule from here*, not a sample-exact splice — a sounding synth keeps sounding), and `follow=True` does it on every edit (the live editor). Tests: the arrangement gets the beats the clip was dropped on (grid-snapped), a nested clip converts through its base, a move leaves the length alone, render→apply→render is a fixed point, and the edited composition's NRT score starts where the clip was dropped.

- ✅ **C33 — Attach an envelope to the event it shapes**: the algebra already had the answer, and the editor now reads it. An `Aggregate` whose members **start and end together** — its derived temporal relation is *simultaneous* — is one thing on the timeline, so the editor draws it as **one clip with layered bodies** (the curve over the note) and drags it as one: the voice cannot outlive its envelope, and the envelope cannot be left behind. Each body keeps its own value axis, and a curve edited on such a clip finds the automation inside the aggregate. An element is also named for **what it is** (an automation is an *envelope*, named for the control it drives — not the `Element` that happens to wrap it).
- ✅ **C32 — The editor's transport** (with G22i): `Editor` owns the transport the multitrack view implies — `position` (in beats, live while playing), `play`/`pause`/`stop` and `locate`, plus `extent()` (the composition's length, **read from the arrangement**, so dragging a clip past the end lengthens the piece and it plays to its new end — a fixed length used to cut playback short). A `"locate"` from the host (a click on a lane's ruler) seeks the playhead: playing, it re-renders from there (so a seek also applies a pending edit); stopped, it moves the cursor the lanes draw. The two playheads stay distinct: the clock-anchored line that sweeps while playing, and the static cursor of a stopped transport.
- ✅ **C31 — A placement's length is what you hear of it**: rendering honors the *placement* `dur`, not only the element's own — a clip's length **trims** what it plays (events past the placement's end are dropped; a single-event element sounds exactly that long, through a copy — a placement never rewrites the element it places). Resizing a clip in the editor was until now a purely graphical act. Alongside it, `Editor.dirty`: an edit no longer interrupts what is sounding, it *marks* the composition, and the next transport action (a play, a resume after pause, a rewind/seek) re-reads it — rendering always re-flattens the arrangement, so it plays the clips where they now are. The editor also keeps its clip registry truthful after an edit, so a second drag measures against the current placement, not the drawn one.
- ✅ **C30 — The composition loop, end to end** (editor Fase 3C, closes Fase 3): the example, the docs and the last gap in between. A `Vector` element now **renders**: a buffer is data, so it sounds through the def *named to play it* (`Vector(buf, instrument="take")`, whose event carries the buffer number in a `buf` control and sets `legato = 1` so the take sounds its whole length) — the "needs an instrument, later phase" note from the compositional rendering, closed on the arrangement's own terms (no built-in sampler def; see `docs/decisions.md`). `Editor.window` lets a script's loop notice the window closing, and the editor's widget ids start clear of the host's auto-assigned window ids. Example `examples/editors/composer.py`: a take bounced offline and loaded from disk, a melody and a bounced pattern, composed, rendered as a multitrack window, dragged and re-rendered on the fly. Docs: the Python book gains a composition page (the arrangement's elements, grouping, rendering, and the editor's mapping and unit bridge); a manual smoke step for the audible/visual loop.

- ✅ **C38 — The session document: concrete material with provenance** *(opened 2026-08-13 with the GUI host's H track; **relocated 2026-08-14 to `crates/clausters-document/PLAN.md`, O8**, and kept here as a pointer; **O8 shipped**, which is what closes this)*. The decision that fixed its contents is unchanged and is the one worth reading twice — **an algorithm is never serialized, the way a project file never serializes a plugin**: a document holds concrete material, configuration (a generator's own settings as an opaque blob it never interprets) and provenance, the reference to the scripts that generated it. What moved is where it is implemented, and why: the `standalone` host is the other writer of the same format, and a format with two writers in two languages is a format that drifts — so the document became a crate every mode links, and this client binds it rather than defining it. The Python half that remains is a refactor rather than a format: **O8 landed the format and O10 the binding**, so `clausters.form` already writes and reads the crate's document losslessly and id-stably (`to_document`/`from_document`, `to_session`/`from_session`), and an edit already goes through the crate's own `apply` (`_native.document_apply`) rather than through a second implementation here. What is still this client's own is the **object model** - `Aggregate`, `Element` and the rest are Python objects with a conversion, not accessors over a shared tree. That is what the crate's decisions asked for (*the clients round-trip; they do not hold handles*), so this stays open as a refinement with no consumer waiting on it rather than as a gap.

  **Two writers, one format, disjoint subsets.** The client writes all of it; a `standalone` GUI host writes what its own editing can hold, as any program does. Which forces the rule that keeps that safe, and it is the same invariant the widget protocol already runs on (an unknown widget is laid out, not painted, and never dropped): **what a writer does not understand, it preserves**. A session authored from Python, opened in the standalone editor and saved back, must come out with its generator references intact — losing them there would lose the piece. The one concurrency guard needed: a save carries the version it was loaded at and is refused if the file moved underneath, which turns a silent overwrite into an error; no locking, and no merge machinery, because the two writers are two deployments and not two live editors.

  **Boundaries, recorded so the milestone does not grow:** the document is not the undo history (that is the host's, per session, never written — GUI H track), a save is not an undo boundary, and the document does not persist logical material even when it can point at it. Python: `form` reads and writes it, the `Editor` opens and saves one; `docs/decisions.md` for the plugin analogy and the preserve-what-you-do-not-understand rule; the client book's composition page for the user-facing half; an example that saves a composition, reopens it and re-renders.

### The generic editor: one editor per domain, and `edit(x)` (client arc, phased)

`Editor` was written for one model — the arrangement — and every view it has
grown since is a **mode** of it (`open_pianoroll`, `open_signal`) rather than a
view in its own right. What this track is pointed at is the verb the whole
document arc was pointed at: **`edit(x)` opens an editable view over a bare
structure the way `plot` opens a static one** — a `Timeline`, a buffer, a
break-point curve — and returns the handle the edited data is read back through.
*(It replaces the "Future directions" entry of the same name, which was owed by
`crates/clausters-document/PLAN.md`'s `O19` — that milestone closed saying these
"are written in their plans" and they were not. What it did leave is the floor:
the history is not an editor's to hold, and `Editing` is what a standalone
structure registers itself in.)*

**What the views actually edit, counted rather than remembered.** The host emits
edit-backs for six kinds of data and this client applies four of them:

| The view | What it writes back | The structure | Applied by |
|---|---|---|---|
| `waveform`, a clip's take body | `sample`, `draw`, `cut`, `paste` | a buffer's samples | **nobody here** — only `clausters-gui --session` |
| `pianoroll`, a clip's notes body | `notes`, `osc` | a `Timeline` of events | `Editor` (`osc` unrouted — see "Found by use") |
| `bpf`, a clip's points body | `points` | a break-point curve | `Editor` |
| `score` | `element`, `transpose`, `insert` | an engraved page | nobody — the examples do it by hand |
| `clip`, `track` | `clip`, `split`, `join`, `layer`, `locate`, `mute`, `solo`, `level`, `height` | the tree | `Editor`, except the four header tags |
| `patch` | `wire`, `move` | a logical aggregate | `Editor` |

Two of those rows are why this is a track and not a rename. **Sample editing
exists in the host and in no client**: `editors/session.py` draws over a take
because the standalone host owns the document there, and the identical gesture
from Python reaches nothing. And **`mute`/`solo` are not in the arrangement at
all** — `Track` wraps a `Timeline` and has neither — so they are widget props
whose edit-backs nobody receives, and what a person sets on a lane header lives
on the screen and does not survive a save.

**What of `Editor` is generic.** Five responsibilities are tangled in its ~3200
lines: it draws a GuiDef from a model, routes a tag onto an edit, records that
edit through the crate and projects the outcome onto Python objects, acknowledges
(`seq`/`version`, `_correct`, `_resync`, `adopt` and the fan-out to the other
views), and drives a transport. **The fourth is entirely generic** — it talks
about versions and windows and never about what was edited — the second is a
dispatch table, and only the rest is the arrangement's. So the base class is the
window, the view registry, the version protocol, the undo walk and an abstract
`route`; `FormEditor` is that plus the tree and the transport, and a roll, a
curve or a waveform is that plus one widget and one domain.

**Where a rule lives, decided 2026-09-02 with the user: the crate holds how an
edit inverts, the client holds the projection.** `_apply_points` knows "the
points are now these" in Python, `applyPoints` knows it again in TypeScript, and
the crate already knows it — which is the duplication the non-divergence rule
exists to stop, and the kind no compiler finds. So a domain is
`history::Editable` in Rust (`crates/clausters-document/PLAN.md`, `O20`) and
`edit(x)` needs three things per type and no more: the domain name, the
serializer and the projector onto the client's own object.

**And `Editing` is two layers wearing one name.** It is documented as one
composition's context and cached on the root element, but what the crate calls
`History` is a **registry** and what it calls `Log` is the arrangement's face of
it. The arrangement's state (`document`, `by_node`, `next_node`, `rederive`)
belongs to that face; the registry is one **editing context** over whatever is
open, and a structure registers itself in it. A bare structure therefore has a
`History` and **no `Document` at all** — the document exists only for the
arrangement's leg (`log::Tree`), which is the confusion `Editing` carries today
by holding both under one name.

**"Session" is taken twice already and never names this.** `Session` is the
client facade over a server, a clock and a host (`Session.live`/`nrt`/`embed`),
and a *session file* is the format `to_session` writes (a document plus its
`sources` table) — which is what `C48` below is about, and the only sense the
word carries in this track. **What an editor holds is not a session in either
sense and must not be called one**: it is the **editing context**, and it is
*transient state of the run* — the thing that is never written to a file and
goes when the data goes. The crate's own prose calls that "session state"; here
it does not, because two of this project's own structures already answer to the
word and a third meaning is how a reader ends up looking for it on disk.

**Which leaves one thing genuinely undecided, and it is named rather than
assumed: where the ambient registry hangs.** The direction said "the ambient
session's, or one the caller passes", and the second half is settled — a
`history=` argument, so a `GuiDef` composing a roll and a curve passes one and
undoes across both in one order. The first half is not: `Session` is the obvious
holder (it already owns the server, the clock and the GUI host, and a piece is
edited inside one), but nothing on it holds an editing context today, and a
process-wide ambient registry beside `ambient_host()` reaches the scripts that
never build a `Session` at all. **The choice is `C49`'s to take**, with its own
reason written down, and it must be the same choice in TypeScript.

**Quarantine, and what it means here.** `form` and the multitrack are not
removed: they are what three books, both example directories and the whole
composed case stand on, and taking them out of the API would break all of that to
prove a point. What is frozen is their **surface** — nothing new goes into `form`
or `Editor` (mute and solo, recording, the score as an element, the OSC lane)
until the domains below exist, because those are precisely the additions that
would deepen the confusion this track is here to undo. **The rename comes with
the split** (`C49`) rather than at the end: `Editor` is the name of the generic
class, so the arrangement's cannot keep it while the generic one is being
written under some placeholder — that is how a placeholder becomes the API.

Three neighbouring "Future directions" entries are part of this design and are
read with it rather than separately: "`Track` wraps a `Timeline`, so the tree has
two ways of placing things" (the events domain's model question), "A drawn curve
is a list of points, and `Env` is an envelope for `EnvGen`" (the points domain's),
and "The mapping exists and is private to the `Editor`" (what a structure plays
through once it is editable on its own).

- ✅ **C48 — Reopening a session gives back the structures, not a description.**
  First, because `edit(x)` over samples is only half a verb without it:
  `from_session` rebuilds the **tree**, but every leaf that is code comes back as
  a bare reference unless the caller passes `resolve=`, and the `sources` table is
  handed back as data — nothing loads the takes into buffers again. So: a
  resolver over the session's own table (buffers read from `sources` onto the
  server, defs looked up in the store, a generator left frozen with its
  `rendered` as the floor, which is already the documented contract), which is
  what makes "edit these samples" name a buffer that is on the server and a file
  on disk. It settles the two things the header tags exposed:
  **`mute`/`solo`/`level` are the composition's** and belong in a node's
  configuration, so they survive a save and a reopen, while **`height` is the
  view's** and belongs in no document. And it names where recording lands —
  `RecordingStream` produces a buffer today and nothing places it as a take,
  which is the other half of why the domain reads as confused. *Acceptance:* a
  session written here, reopened here, gives buffers that sound and lanes that
  are muted the way they were left; a generator with no resolver still draws and
  plays what it last rendered.

  **Done 2026-09-02.** Four things, in both clients and in one commit
  (`sessionResolver`/`sourcesOf`/`take`/`mixingOf` are the TypeScript spellings;
  the calls and their order are the same).

  - **`session_resolver(session, *, server, folder, defs)`** — a `resolve` over
    the table, handed to `from_session`. Each file is read **once per source
    id**, before the tree asks: two clips over one take are two windows onto one
    buffer, and resolving each window on its own gives them two buffers that
    drift apart on the first edit. A *volatile* source, and a file that has
    moved, come back frozen — half a session is worth opening, and one moved
    file is not the difference between a piece and nothing. Reading is
    asynchronous in the web client and not here, so the takes are read *while
    the resolver is built* and the resolver itself is the same synchronous
    function on both sides; the `await` is the language's, not a different call.
  - **`sources_of(element, *, folder)`** — the table built from the arrangement,
    which is `to_session`'s own error message as a function. It needed one new
    fact: **`Buffer.path`**, the file a buffer was read from, which is the one
    thing a slot number cannot say. A buffer allocated in this run is written
    *volatile*. And the second save turned out to be where the format lost its
    own contents — a piece opened with no resolver came back holding
    `FrozenSource`s that had forgotten where their samples were, so
    `from_session` now **locates** each of them from the table it just read.
  - **Mixing is the composition's, height is the view's.** `Element` grew
    `mute`/`solo`/`level`; they ride in the node's **configuration** (the same
    opaque door a leaf's code uses, which also puts them in `leaf_config` — a
    `Configure` that started from a config without them would unmute a lane on
    every curve edit) and they are honoured by `flatten`, all three inherited
    down the tree. The editor draws them on every lane header and routes the
    three tags through the log like any other edit, and answers `"height"` as
    the screen state it is. One thing this forced, found by drawing: **a view
    flattens unmixed** (`mixed=False`) — a muted lane keeps its clips, its notes
    and its length, or the picture reports silence as absence.
  - **`take(buffer, …)`** — where a recording lands: a `Vector` whose length is
    the samples' own, which is the line every script wrote by hand.

  What is **not** here, and is written where it is read: the standalone host
  *carries* mixing across a save (its config is opaque) and does not draw it —
  its lane header is not bound to a node. That is `crates/clausters-gui/PLAN.md`'s.

- ✅ **C49 — `Editor` is the generic one, and the arrangement's becomes
  `FormEditor`.** The split and the rename are **one milestone**, because the
  name is the point: `Editor` is what a person calls to edit a buffer, a curve
  or a timeline, and it **imports nothing from `clausters.form`**. What is named
  `Editor` today was written for the arrangement and becomes `FormEditor`, no
  alias, with both books and every example moving in the same commit. Doing the
  extraction first under a placeholder name and renaming afterwards is how a
  placeholder becomes the API.

  **How the generic one is modularized, since it orchestrates rather than
  performs.** Four collaborators, each testable without the others, and the rule
  that fixes the boundaries is that an editor owns **neither the data nor the
  history**:

  - **`View`** — draws the `GuiDef` of *one* structure and keeps the registry
    from widget id to what it shows. The only per-domain thing on the graphic
    side, and what `_draw_signal`/`_draw_pianoroll` already are without being
    separable.
  - **`Domain`** — the data adapter: structure → payload, payload → the client
    object (the projection), plus the entry's label and its coalesce key. It
    does **not** know how an edit inverts — that is `history::Editable` in the
    crate (`O20`) — and it does not draw.
  - **`Echo`** — the acknowledgement protocol: `seq`/`version`, `_stale`,
    `_correct`, `_resync`, `_acknowledge`. Entirely generic, and today
    interleaved with the routing; on its own it is testable with no structure at
    all.
  - **The editing context** (what `Editing` is today) — the `History`, the list
    of views, and the `turn` that answers the other windows. The editor **asks
    for it and never builds one**, which is `O19`'s rule restated where it can
    be enforced.

  So `Editor` itself does three things: opens the window through its `View`;
  dispatches an event — the tags that are **not** edits (`selection`, `view`,
  `view_x`, `view_y`, `layer`, `focus`, `locate`) it answers generically, the
  ones that are go to the `Domain` and from there to the `History` — and walks
  undo/redo applying the legs the pile hands back. **Transport and render are
  not here**: they are `FormEditor`'s, because a bare structure at most sounds,
  it has no piece to move over.

  **Where the files go: editing is a subdomain of the GUI, so it is a
  subpackage**, the way `notation/` already is — `clausters/gui/editing/`, with
  `editor.py` (the orchestrator), `view.py`, `domain.py`, `echo.py`,
  `context.py` (today's `Editing`: the history, the views, the `turn`) and
  `formeditor.py`. Today's `gui/editor.py` and `gui/editing.py` are what it
  absorbs, and `gui/editing.py` **splits** on the way in: the registry half is
  generic and stays in `context.py`, the arrangement half (`document`,
  `by_node`, `next_node`, `rederive`) goes with `FormEditor`, which is whose it
  is. `clausters.gui` keeps exporting `Editor` and `FormEditor`, so the import
  path a script writes does not move; what moves is the module path four places
  name (`gui/ids.py`, `gui/__init__.py`, `form/__init__.py`,
  `docs/architecture.md`), and they move in this commit. The TypeScript side
  mirrors it literally — `src/gui/editing/` with the same six files plus its
  `index.ts` — since the module tree is one tree in two languages (`W21`).

  **`FormEditor` is then `Editor` plus what only a tree has**: the held
  `Document` and the node index, the several views of one composition, the
  lanes/clips/patch registries, and the transport. **No new surface** in either
  class beyond the rename — `edit(x)` is `C50`'s — which is what makes this safe
  to do before the domains exist.

  *Acceptance:* `Editor` and its four collaborators import nothing from
  `clausters.form`, and a test drives one over a plain structure with no
  arrangement anywhere; `FormEditor` keeps every public name today's `Editor`
  has, so `editors/two_windows.py`, `editors/multitrack.py` and
  `editors/composer.py` run unchanged by hand after the rename; `Echo` is
  exercised by a test that never touches a structure; the suites pass with no
  test edited to accommodate the split, only the rename.

  **Done 2026-09-02**, as written, in both clients and in one commit.

  **The open question, taken: the registry hangs on the data, and there is no
  ambient one.** The two candidates named above were `Session` and a
  process-wide registry beside `ambient_host()`; the answer is neither, and the
  reason is the rule the whole design rests on — *a history belongs to the data,
  never to a view*. A structure carries its own context (`Editing.of` caches it
  on the object), so two editors over one thing find one history with no
  registry to consult, and a composed view over several structures passes one
  (`context=`), which is the half that was already settled. An ambient holder
  would be a **second way to answer one question**, and the two would disagree
  the first time a script edits a curve outside the `Session` that made it — or
  in no `Session` at all, which is most scripts. It also keeps the lifetime
  right for free: the context dies with the data, which is what "never
  serialized" asks for, where an ambient one outlives every piece it ever held.
  The same choice in TypeScript, by the same route (`Editing.of` over a
  `WeakMap`, plus the `context` option).

  What else the doing decided beyond the plan:

  - **`FormEditor` inherits.** "`Editor` plus what only a tree has" is a
    subclass, so `apply`/`_deliver`, the unit bridge, the ids, the echo
    delegation, `undo`/`redo` and the labels are written **once** and the
    arrangement overrides five hooks (`draw`, `_route`, `_owns`, `_resync`,
    `_restructure`) plus `_step` — the tree walks its history through the `Log`
    over a document, the generic one projects a payload per structure. The base
    calls what it edits `structure`; `FormEditor` keeps `element` as the
    arrangement's word for the same slot, so its 3 000 lines were not touched to
    rename a field.
  - **`Editing` splits by subclass, not by copy.** `FormEditing` (in
    `formeditor.py`) is the generic context plus the held document, the node
    index and the id to mint next, and `Editing.of` is a classmethod so
    `FormEditing.of` mints the right kind.
  - **`_resync` is the view's answer, sent by the `Echo`.** The plan listed it
    under `Echo`; what a widget *should be drawing* is per-domain, so the
    protocol asks the view (`View.props`) and `Echo` owns only when and how it
    goes out. That keeps `Echo` testable with nothing behind it, which was the
    point of naming it.
  - **`FIRST_VERSION` is defined twice on purpose**, in `context.py` and in
    `form/document.py`. One is what a *file* says its version is, the other what
    an editing context counts from; they are the same number, and a generic
    module importing the arrangement's would be the dependency this subpackage
    exists to refuse. Written down where both are.
  - **Two `View`s, one package.** `clausters.gui.guidef.View` is a tree you can
    open; `clausters.gui.editing.View` is the picture of a structure. Only the
    first is exported from `clausters.gui`, and the web client mirrors it by
    exporting the collaborators as the `gui.editing` namespace rather than
    flattening them.

  What the split cost in tests: **nothing was edited to accommodate it** — only
  the rename, plus two import paths that named the module. `tests/test_gui_editing.py`
  is new and drives a generic editor over a plain object with a test-local
  `Domain` and `View`, which is also the shape `C50`'s three domains take.

- ✅ **C50 — `edit(x)` over the three fundamental structures** *(waits on the
  crate's `O20`; ported in the same commit as the web client's `W28`)*. The verb
  and the three editors under it: `edit(buffer)` → a `SamplesEditor` over a
  `waveform`, `edit(curve)` → a `PointsEditor` over a `bpf`, `edit(timeline)` →
  a `NotesEditor` over a `pianoroll`. Each registers **its structure** in the
  ambient editing registry, draws one widget, routes its own domain's tags and hands
  the edited data back through the object the caller already holds. This is where
  `"sample"`, `"draw"` and `"osc"` are routed for the first time, and where a
  sample edit finally has a client-side path: the payload's own inverse into the
  history, the values onto the server's buffer (`/buffer_setRange`), the picture
  acknowledged after the samples are pushed and not before.

  **What of this waits on `C48`, stated so the order is not re-derived later.**
  Everything here is buildable over a structure the calling process **holds** — a
  buffer it loaded or generated, a curve it built, a timeline it filled — and
  that covers the whole acceptance below, which is why the two are separable at
  all. What it does not cover is the structure that came back from a **file**:
  after a reopen the buffer is a row in the `sources` table and not an object, so
  `edit(x)` has nothing to be handed and a sample edit has no server buffer to
  write to. Taking `C48` first is therefore not a dependency of the code but of
  the verb being worth having: without it `edit(x)` works for the run that built
  the data and stops at the one that reopened it.

  *Acceptance* (the direction's own, kept verbatim): `edit(x)` called twice over
  one structure gives two windows and **one** stack, and an undo in either
  updates both; a client builds a curve, edits it in a view and reads the edited
  points back with no composition involved; a `GuiDef` composing a roll and a
  curve undoes across both in the order the edits were made. Plus this track's
  own: a stroke drawn over a buffer's samples from Python changes what the server
  plays, and `Ctrl+Z` puts it back; and — the clause `C48` is what makes
  writable — the same stroke over a take of a **reopened** session does the same.
  An example per structure, since nothing in CI runs one.

  **Done 2026-09-02**, in both clients and in one commit, with an example per
  structure in each (`editors/edit_curve.py`, `edit_notes.py`,
  `edit_samples.py`, and the three pages beside them). What the doing decided:

  - **The crate holds the inverse, and now there is a door for it.** `O20` named
    the vocabularies and bound the coalesce key; the other half was still being
    computed per language, which is the divergence the first door existed to
    prevent. So `domain::edit` (crate) and `clausters_domain_edit` /
    `domainEdit` (both seams, `CORE_ABI_VERSION` 35→36): the state goes in with
    the payload and comes back as what the structure now is **plus** the payload
    that puts it back, one call because the inverse has to be read before the
    edit lands.
  - **Two domains answer nothing there, and it is a finding rather than a
    limit.** The tree needs a version to check against and a grid to snap to,
    and has `clausters_document_apply`. A span of **samples** is a borrowed view
    by construction — the frames are in a server buffer — so the crate holds no
    state to invert, and the protocol had already solved it: `"draw"` and
    `"sample"` carry what they replaced, so nothing is read back to undo a
    stroke. What the domain shares is the payload's shape and its coalesce key,
    and where the state lives is the client's. Written into both books.
  - **A curve's segment shapes had nowhere to go.** `points::Point` was a
    position and a value, so a curve edited through the vocabulary came back
    **straight** — the shape of each segment silently dropped. `Point` grew the
    `data` field `Event` already had: deciding what a shape *is* stays refused,
    carrying one is not the same act.
  - **An identity is per structure, not per view.** Found by the acceptance's
    own first clause: `edit` twice over one curve minted two identities in one
    pile, so the second window's undo walked legs naming somebody else — a dead
    button. `Editing.identity` is now the door, and `Editing.register` stays for
    a caller routing its own structure.
  - **The web client queues a stroke's write.** A page's buffer calls are
    asynchronous where Python's are not, and `Domain.project` answers *whether*
    the edit lands rather than when — so the writes are chained in order, since
    two strokes over one span that raced would leave the buffer holding the
    first. Named in `docs/bindings.md`'s sense of `idiom` and written in both
    books.

  What is **not** here: `"osc"` still reaches no branch — a roll's OSC lane is
  the timeline's non-note items, which `NotesDomain` keeps across an edit and
  does not yet let a hand move. It is the events domain's second verb and it
  waits for one to exist.

- ✅ **C51 — `FormEditor` composes the views it used to contain** *(done
  2026-09-02, with `W28` in the same commit)*. The rename happened in `C49`;
  this is the collapse it was for. `open_pianoroll` and `open_signal` stopped
  being modes with private draws and became `edit()` over the part of the
  composition the window is pointed at, joined to the piece's editing context —
  so a `FormEditor` holds `Editor`s rather than reimplementing them, which is
  the claim the whole track was worth. `_draw_pianoroll`, `_draw_signal`,
  `_source_of`, the `_mode` field and the `_signals` registry are **gone**, not
  wrapped; what replaces them is `_compose`, `FormEditor.composed` and two
  constructors.

  **What made one undo order possible, and it is the part worth reading.** A
  history entry can name several structures, and the two editors write in
  different vocabularies: the multitrack's legs are intents on a document, a
  stroke's leg is the crate's `samples` — which the document's own face
  (`Log.undo`) drops on the floor, because it filters to what it can read. So
  the walk stopped being the walker's: `Editor._step` takes the step off the
  shared `History` and hands the legs **round the context**, and every editor
  projects the ones naming its own structure (`project_legs`), after which the
  one that walked draws (`reflect_step`) and the rest are told on the way out of
  the turn as they always were. `FormEditor` overrides the pair: its legs go to
  the held document and through `_project`. Without this, Ctrl+Z over the
  multitrack after a stroke stepped the cursor and moved nothing — a dead
  button, and the exact failure the shared pile was placed to avoid, one level
  up.

  Four smaller things the work forced, each because something was wrong rather
  than missing: a composed view has **no piece of its own**, so a ruler click
  and a marquee are handed up through `composed_in` (a seek of the composition,
  and a selection *of the element that view draws*); `extra` moved onto the
  generic `Editor`, since the script's own panel belongs to whichever window it
  was asked for; the measure stack moved to `samples` with `MEASURES`/`measures`
  public in both clients, because it is the `SamplesView`'s and not the
  arrangement's; and `open_signal`/`open_pianoroll` **stopped overwriting the
  editor's host** — the multitrack already answers one, and taking the second
  window's silently sent every acknowledgement to the wrong place, invisible in
  the ordinary case where the two are the same object.

  A generator's roll is now refused **before the hand tries**: what it produced
  is bounced onto a timeline of its own and the widget is told `notes_editable`
  is false, instead of unwinding each drag after the fact.

- ✅ **C52 — The client's event loop: `edit(x)` opens, and nobody writes a drain
  loop** *(designed and done 2026-09-04 with the user, off a throwaway prototype
  whose three measurements are below)*. `edit` is the **only** verb in the client that
  hands back something unopened: `plot`, `scope`, `plot_def` and `View.open` all
  resolve the ambient host, open, and return a handle the script may discard.
  And it is the only one that then asks the script for a loop — `while
  editor.window is not None: editor.poll(...)` — which **43 example files**
  currently spell out by hand. Both halves are one gap: there is no place in
  this client where inbound host messages are drained, so the drain is copied
  into every program that wants one.

  The same absence shows up twice more. `WindowHandle.on_closed` and
  `PlotWindow.on_closed` fire only in the programs that happen to pump, so a
  callback the docstring promises is delivered by the caller. And the standing
  rule that a routine must never block the clock thread has **nowhere to defer
  to**: `OscReceiver` can already hand a handler to `clock.sched(0.0, ...)`, and
  there is no equivalent for anything that touches a window.

  **Two pieces, because the loop and the clock are not the same object.**

  - **`EventLoop`** — the machine every application event loop is: registered
    *sources* (the host's socket, timers, a cross-thread post queue), **one
    wait** over all of them bounded by the nearest timer rather than a fixed
    sleep, a wake channel so another thread can break that wait, an iteration
    with **fixed phases** (due timers → ready sources → dispatch → deferred), and
    `run()` / `stop()` / `iterate(timeout)` so it can be driven by someone else's
    loop (a notebook, a test) instead of owning the thread.
  - **`AppClock`** — the clock face over it, a sibling of `TempoClock`, in
    **seconds**: `sched`, `play(routine)`, `defer(func)`. This is sclang's
    reading and it is the substance of the split: the timer source of the app
    loop *is* a clock, so an animation is a routine that waits, not a second
    scheduling vocabulary beside the one the client already has. Beats stay
    `TempoClock`'s; this is the application, not the music.

  **The precedent is inside this client already**: `base/_oscinterface.py`'s
  `OscReceiver` is a daemon thread with its **own socket** (`settimeout(0.1)`)
  that optionally hands each handler to a clock. "Receiving thread, then deliver
  to a clock" is how this client already talks to the audio server; what is
  missing is the GUI's half of it.

  **What goes to Rust, and it is almost nothing — measured, not assumed.**
  `clausters-core::tempoclock::Scheduler` is already the timer queue this needs
  (a min-heap by time, stable insertion order, `pop_due`/`remove`), and
  `TempoClock` already binds it; the `AppClock` binds the same one keyed in
  seconds instead of beats, and no second queue is written. Nothing else is worth
  moving down: the wait, the thread, the GIL and the callback invocation are the
  language's by definition, and a sans-io phase machine would shuttle opaque ids
  across the FFI to decide "what is due" (that is the `Scheduler`) and "who gets
  this" (that is a dict). The two problems the prototype actually found — the GIL
  and the socket — are precisely the two a shared crate cannot own.

  **The web client is not waiting on this; it already has it.** `gui/host.ts`
  says so in as many words (*"Nothing pumps... the browser pushes"*) and routes
  `/gui_event`/`/gui_closed` to the handles as they arrive; none of its examples
  drain anything. So this milestone runs the unusual direction — **Python
  catching up to a structure TypeScript has by language** — and the phase
  contract is read off the browser's rather than invented here. What the port
  owes is the surface: `edit(x)` opening, `Editor.close`/`onClosed`, and an
  `AppClock` whose engine is the page's own loop (`clients/web/PLAN.md`, `W29`).

  **Three decisions, taken from measurements rather than from taste** (the
  prototype, 2026-09-04, discarded after the run):

  1. **The loop holds a lock across a whole applied message, and the read side
     can take it.** `NotesDomain.project` does `clear()` then re-`add`, so a
     reader can see a half-rebuilt timeline. Measured, one thread applying while
     the main thread reads: **0 torn reads in 3.2 M** at 8 notes and **0 in
     214 k** at 300 — and **21 191 of 24 150 (87.7%)** at 4000, where the
     rebuild finally outlasts CPython's 5 ms switch interval. That is the worst
     possible shape (invisible in every small test, systematic in a real piece),
     so the lock is not optional. Its cost is a tight-loop reader losing ~30% of
     its reads, which is nothing in use.
  2. **A reply is not an event: the loop routes it to whoever asked.**
     With the drain thread running, `GuiHost.query` lost its `/gui_info`
     intermittently (1 of 3); with a ten-line reply slot, 3 of 3. There is
     exactly **one** such call site, and today's `query` is already fragile
     without any loop — it requires the *very next* datagram to be `/gui_info`,
     so an event arriving mid-query already breaks it. The loop is what makes
     that correct, not what endangers it.
  3. **The loop gets its own thread.** sclang's `AppClock` runs on the app's main
     thread and inherits its safety for free; here the main thread is the user's
     script, so it cannot. `OscReceiver` is the precedent and the audio server's
     event sequencing is the reason: a shared thread would let a window's drain
     delay it.

  **`edit(x)` then opens** on the ambient host — the rule `plot`, `scope` and
  `View.open` already follow — and returns the `Editor` of the structure's kind,
  which is already one per window and one per kind. It gains what a handle in
  this client means: `id`, `closed`, `close()`, `on_closed()`. **No
  `MidiEditorWindow` and no per-kind window class**: that would be a second
  hierarchy over the axis `SamplesEditor`/`PointsEditor`/`NotesEditor` already
  is, and every useful member on it would be a back-pointer. Closing the window
  deregisters the editor; the **history survives**, because it belongs to the
  data (`Editing.of`), so re-opening resumes the same undo order.

  **Deliberately out of scope: a shared base class for the four window handles.**
  `PlotWindow.id` versus `Editor.window` for the same thing is untidy, and
  tidying it unblocks nothing. What this milestone does take is the *name*: `id`
  everywhere. The base class is a candidate for later, on its own merits.

  *Acceptance:* `edit(curve)` followed by `print(curve.to_points())` reflects
  what was drawn, with no loop written anywhere; `query` under the running loop
  answers N of N; a 4000-note timeline read from the script while a stroke is
  applied never sees fewer notes than it has; a script holds its window open with
  one call and a notebook needs none; `AppClock.play(routine)` animates a widget
  from a routine, and a routine on the `TempoClock` reaches a window through
  `defer` without blocking the clock.

  **Done 2026-09-04.** `base/loop.py` (`EventLoop`), `base/appclock.py`
  (`AppClock`), the host's end (`loop`, `clock`, `looping`,
  `subscribe`/`unsubscribe`, `deliver`, the reply slot) and `edit(x)` opening,
  with `Editor` grown into a handle (`id`, `closed`, `close`, `on_closed`) --
  plus the three `edit_*` examples, which are this milestone's own acceptance
  surface and lost their loops here rather than in `C53`. Checked by eye: five
  points where the example built four, times and shapes moved, read back off the
  `Automation` with nothing written in the script. Four things the work changed
  or found, each because something was wrong rather than missing:

  - **The lock is not what answers a torn read; a swap is.** Decision 1 said the
    loop must hold a lock and the reader take it, which is true of a handler in
    general and answers nothing for `print(curve.to_points())` -- nobody takes a
    lock to print. So the projection stopped clearing and re-adding:
    `Timeline.replace` builds the new order and binds it in **one step**, and the
    same measurement that gave 87.7% torn reads at 4000 notes now gives **0 of
    5099** with no lock anywhere. The loop still holds its lock across a whole
    delivery, for what a swap cannot cover (several structures written together,
    a handler of the caller's own).
  - **`OscTcpInterface.recv(0.0)` never touched the socket.** It computed a
    remaining budget, found it spent and returned -- so a loop that waits on the
    descriptor itself and then reads with no timeout of its own span on a
    readable socket it never drained. A zero timeout now means *what is there
    now*, which is what the whole select-then-read shape asks of it.
  - **A socket's timeout belongs to the socket, not to the call.** With a loop
    reading on one thread and a script sending on another, `_recv_into_buf`'s
    `settimeout` governed the other thread's `sendall` too. The TCP interface
    grew a lock held over the *timeout*, never over the wait -- the loop reads
    with `timeout=0`, so it never holds it while waiting.
  - **One editor, one window.** `open` on an open editor answered by opening a
    second and orphaning the first, which nothing did until `edit` began opening
    for itself. A second view of one structure is `edit(x)` twice -- two editors
    on one history -- so this now returns the window it already has.

  What is **not** in it, and was `C53`'s: the other 40 examples, and the question
  of whether `open()` should start the loop for every window rather than only
  where an editor or the `AppClock` asks for it. (It should, and `C53` took it.)

- ✅ **C53 — The examples pass: the drain loop is deleted, once** *(done
  2026-09-04)*. 43 example files hand-write a drain today —
  `clients/python/examples/views/` 13 (`editor.py` four times),
  `panels/` 12 (`piano.py` three times), `editors/` 12, `notation/` 4, and the
  root `examples/clock_recorder.py`; `clients/web/examples/` has none, which is
  the same evidence from the other side. They are rewritten against the loop, and
  the pass is where **one decision that cannot be made in the abstract** gets
  taken: a script must still hold its window open until it is closed (a by-eye
  check needs the window to live), while a `# %%` notebook must not block at all,
  since the loop is already running and the cells go on. That asymmetry is
  written once — in the `examples` skill and in the books — rather than
  rediscovered per example.

  It is a separate commit so `C52`'s diff stays readable, and it is entirely
  manual: **nothing runs any example**, so each one that is touched is run by
  hand, and `npx pyright` in `clients/python` covers the call sites afterwards.

  **Done**, and the decision it was here to take came out the simple way:
  **opening a window starts the loop**, for every window and not only where an
  editor or the `AppClock` asks. An open window is the thing that *has* events,
  so having one is what makes a loop necessary — and a plain panel now delivers
  its callbacks exactly as the page does, which is the gap `W29` would otherwise
  have inherited. `pump` and `poll` stand down from the first open window (they
  already did while a loop ran); a script that would rather drain by hand builds
  its window with `define`, which opens nothing this client remembers.

  What the pass added beyond deleting loops, each because the examples could not
  be written honestly without it:

  - **`wait` is the one call a script ends with**, on everything that opens a
    window: `GuiHost.wait` (every window this host opened), `WindowHandle.wait`,
    `Editor.wait`, `FormEditor.wait` (its own window *and* its composed views),
    `PlotWindow.wait`, `PatchWindow.wait`, `ScopeWindow.wait` — with `closed`
    beside each for the same question asked without blocking. Waiting from the
    loop's own thread raises rather than hangs (`EventLoop.is_current`).
  - **The transport ticks itself.** `Transport.update` was documented as "call
    it once per pass of the script's loop", which is a hand-written pump by
    another name and the reason seven examples had one. A `play` now schedules
    it on the host's `AppClock` while the piece is sounding, and it stops when
    the pass does.
  - **`GuiHost.stop` closes the loop** — and the clock over it. A host that
    started a thread to drain a socket had no business leaving it running once
    the socket was closed.
  - **The work that used to ride in the drain loop moved to the app clock**, not
    to a `while` with a stopwatch: the timed restyles in `panels/text.py` and
    `panels/style.py`, the membership demo in `views/linked.py`, and the
    periodic read-outs in `views/take.py`, `editors/two_windows.py`,
    `editors/composed.py` and `editors/multitrack.py`. Those are the examples to
    read for the shape.

  The root `examples/clock_recorder.py` was on the list and does not belong to
  it: its `poll` is the shm IPC ring's, not a GUI host's, and it stays as it is.

### A sequence's structures are objects (client arc, phased)

*(Opened 2026-10-01 by the user, reading what a script can do with a sequence
an editor holds: a client API whose return values are id numbers is not
usable; each should be an object that represents the data structure, as a web
page's DOM would be unusable if it were driven by ids.)*

**The defect.** `clausters.seq.EventSequence` answers and takes **numbers**:
`add` answers an `int`, and so do `add_lane`, `add_expression` and
`expression_to_lane`; `move`, `set`, `remove`, `remove_lane`,
`remove_expression` and `lane_to_expression` take one. Reading is worse:
`entries`, `get` and iteration build `Event(keys)` and drop the event's
`expression`, so a note's curves are seen only in `data()`, as JSON. The web
port has the same surface (`clients/web/src/seq/sequence.ts`). It is the
document's identity leaking through the JSON door into the API. Every other
resource this client has is an object holding its number — a `Bus`, a
`Buffer`, a `Synth` — and so is `Timeline`, whose `add` answers an entry and
whose `remove` and `move` take one. A script holding a sequence has to carry
the document's ids by hand, and nothing tells it what one of them names.

**The principle**, which is the DOM's and holds for every structure a client
reaches through a handle:

1. **What a script creates or reads is an object that represents the
   structure.** The id is inside it; no call takes or answers a number.
2. **The objects are live views over the Rust document** (the handle and an
   id), not copies. A read asks the document, so after a hand moves a note in
   the roll, the object the script holds reads where it now is. A write goes
   through the structure's vocabulary, and through its history when it has one.
3. **One structure, one object.** The sequence keeps an identity map (id to a
   weak reference), so an event read twice is the same object, and objects work
   as keys of a `dict` or members of a `set`.
4. **A view can be detached.** An event that is removed leaves its object
   detached (`sequence is None`, and a write raises); an undo restores the same
   id, and with it the same object.
5. **A collection carries its own verbs**, as `element.children` does: `add`
   answers the object made, and each object has `remove()`.

**The shape.**

```
EventSequence
 ├─ .events        live collection in time order: add, at, range, iteration
 │    └─ SeqEvent       .at  [key]  .automation  .remove()  .event (a free Event)
 │         └─ .automation   collection: add -> Automation
 ├─ .automation    collection: add -> Automation   (curves over the whole sequence)
 │    └─ Automation     .target  .points  to_points/set_points  .remove()
 ├─ .history       UndoHistory: (label) as a context, undo, redo, undo_label
 ├─ .tempo_map     TempoMap
 └─ .midi          MidiSpec
```

```python
seq = timeline.render_events()

level = seq.automation.add({"control": "amp"}, [(0.0, 0.05), (6.0, 0.4)])
top = seq.events.at(4.0)[0]
bend = top.automation.add({"bend": True}, [(0.0, 0.0), (2.0, 1.0)])
coda = seq.events.add(6.0, Event(midinote=74, dur=1.0))

roll = edit(seq)

with seq.history("humanize"):            # one entry, labelled "humanize"
    for event in seq.events.range(0.0, 4.0):
        event.at += 0.01                 # a move
        if event["midinote"] >= 67:
            event["velocity"] = 90       # a set, with the core's coherence
coda.remove()

edit(bend)                               # the points editor, over one note's curve
```

**The history, made public.** What `"humanize"` labels is an **entry of the
structure's history**: the text an undo names, as `"draw a curve"` is the
label of a gesture in the notes editor's intake. The history is the editing
context `clausters.gui.editing.Editing.of` already makes on first ask and every
window over the structure shares; today it is private to the GUI, which is why
a script's edit beside an open editor records nothing, redraws nothing and is
not heard until the next gesture — the gap `crates/clausters-document/PLAN.md`
names under `O4` ("the document moved by a route that is not a gesture"). It
becomes `seq.history`, and it needs no host, so it leaves `clausters.gui`:

- a structure with **no** history — no editor opened on it, nobody asked —
  changes freely and records nothing, so a script that writes ten thousand
  notes keeps no ten thousand inverses;
- a structure **with** one records each change through its objects as an entry,
  and the change is a turn: the other views are brought in step, the playback
  reading it is synced, and `on_change` is called;
- `with seq.history(label):` makes everything inside it **one** entry;
- `seq.history.undo()`, `.redo()` and `.undo_label` walk the same order the
  windows' Ctrl+Z walks.

**Decisions:**

- ✅ **`SeqEvent`, not `SequenceEvent` and not `Event`** *(the user,
  2026-10-01)*. An event of the sequence; the abbreviation keeps it apart from
  `EventSequence`, where the same two words swapped would be hard to remember.
  Not `SeqItem` on the pattern of `OscItem`/`MidiItem`: those are events of
  their `type` now (`crates/clausters-apps/PLAN.md`, `X3.1`), and what a
  sequence holds is events. Not `Event` itself, although the DOM keeps one
  class for a node in and out of a document: `Event` is a `dict`, and its
  `play()` writes into itself (`node`, `server`, the derived keys), so an
  `Event` inside a sequence would write the document every time it was played.
  A `SeqEvent` answers a free `Event` (`.event`) to play or to copy.
- ✅ **"Lane" names four things, and each gets its own name first** — a
  rename that lands **before** `C57`, so the objects are written once with
  the right names. The inventory (2026-10-01):
  - the multitrack's **take lane**: the several lanes a track holds, one of
    which plays (`Track.active`) — comping. `multitrack::Lane` and
    `view::LaneView` in Rust, `Lane`/`LaneView` in both clients.
    ✅ **`TakeLane`** *(the user, 2026-10-01)*, and `TakeLaneView`: the
    prefix says what it holds, and leaves no "lane" in the project
    unqualified.
  - the multitrack widget's **row**, which draws a *track* (`picture.rs`: "a
    row is a track, showing the lane it plays") and is named `Lane` anyway —
    `clausters.gui.multitrack.Lane`, `gui/multitrack.ts`'s `Lane`, the host's
    `structures/clips.rs::Lane` and `document/tree.rs::LaneRow`. It is the
    whole row — its identity (a clip names the row it is on), its height, and
    the state its header is drawn from (`track::Header`, built from it on every
    draw) — and it is not a `Track`, nor the `TrackView` the session saves
    beside one. ✅ **`TrackRow`** *(the user, 2026-10-01)*, which also tells it
    from the automation rows stacked under it. **The wire follows** *(the
    user, 2026-10-01)*: the `multitrack` widget's `lanes` prop becomes
    `tracks`, a clip's `lane` field `track`, and the host's `"lanes"` report
    `"tracks"` — in `docs/gui-protocol.md`, the host, `clausters-editing`'s
    projection and reader, and both clients' builders.
  - `clausters.gui.multitrack.Multitrack`, the client's record of what one
    multitrack widget draws, under the document's `Multitrack`'s name: a
    second way to hold a multitrack, with no document, no history, no sources
    and no playback, which nothing but the tests uses. ✅ **Deleted** *(the
    user, 2026-10-01)*, in both clients, with its `Clip` and its row class,
    and **the `multitrack` builder with it** (`guidef.multitrack`, its port in
    `guidef.ts`): a multitrack drawn with no document has nowhere for an edit
    to live, the editor's window is composed by the crate and never by the
    builder, and its one other caller is a column of `panels/gestures` (both
    clients), which goes — the waveform, the roll and the ruler there show the
    same gesture table. `TrackRow` is the host's alone, the host's `multitrack`
    element stays (the editor draws with it), and `edit(multitrack)` over the
    document is the one way a script holds a multitrack.
  - the server's **event lane** (`/lane_new`, a transport's events as data).
    ✅ **`EventLane`** *(the user, 2026-10-01)*: `clausters_core::lane`'s
    `LaneData`, `LaneNote`, `LaneVoice`, `LaneMessage`, `LaneMidi`,
    `LaneUmp` and the engine's `LaneTag` take the prefix; the commands, and
    the `Server.lane_*` methods named after them, stay.
  - `EventSequence.lanes`, the **curves over the whole sequence**: an
    `Automation`, the one Rust type a `Track` and a `Region` hang too.
    ✅ **`automation`** *(the user, 2026-10-01: the multitrack's document uses
    the multitrack's names)*, as `Track.automation` is — the field, the intents
    and both clients' verbs. **An event's curves are its `automation` too**,
    as a region's are, and not its `expression` *(the user, 2026-10-01)*: what
    MPE's word added, the target already says (`{"bend": true}`), and the two
    moves between the levels (`lane_to_expression`, `expression_to_lane`) are
    renamed with them.
  - the roll's **markers**, which the code calls a lane (`osc_lane`, "the
    marker lane", "the markers lane", the `osc` tag) and are not one: the
    sequence's events of type `"osc"`, drawn as `(time, label)` marks on the
    roll's axis, read-only. The strip that shows them is not a structure, so
    "lane" goes. ✅ **`OscMarker`** *(the user, 2026-10-01)*: the prefix keeps
    them apart from `Multitrack.markers` (`Marker`, a named point on the
    timeline that sends nothing), which keeps its name.

  **`Automation` is one object read by four containers**, and stays one name.
  The struct, its points, its `points` vocabulary, the host's curve element
  and the tabulation are the same in all four; what differs is the container's
  reading — the axis (`Track`: seconds from the multitrack's start; `Region`:
  seconds from the region's; the sequence: beats from its start; an event:
  beats from the note's, running past its end) and the target's vocabulary
  (`{"port": ...}` on a track, `{control|bend|pressure|timbre|cc}` with
  `channel`, `min`, `max` in a sequence). ✅ The type's doc comment said "`at`
  is in seconds", which was false in two of its four uses; it says what each
  holder makes of it now *(with the rename)*. ✅ `at` was an untyped `f64`
  among `Second` and `Beat` positions: a `Point` is shared with every other
  curve, so typing the axis per holder is a generic `Automation` (or a point
  per unit), a change of its own rather than a rename's. **Done 2026-10-08**,
  as the generic: `Point<T>` and `Automation<T>` over the crate's
  `timebase::Axis` -- `Second` on a track and a region, `Beat` on a sequence
  and an event, plain `f64` (the default) for a curve nothing places. The
  wire is unchanged, so neither client moved; what is shared over curves
  (sampling, drawing, comparing) is generic over the axis and leaves it only
  through `Axis::number`.
- ✅ **`UndoHistory`, not `History`** *(the user, 2026-10-01)*: what
  `seq.history` answers. `History` is already the crate's pile in both
  clients (`clausters.document.History`, the structures registered and the
  walk), and the two would be exported side by side in the web client's
  index; the prefix says what it is to a script, the undo order its editors
  share.
- ✅ **No structure is constructed with an id** *(the user, 2026-10-01: a
  defect to correct)*. `clausters.multitrack.Automation` requires `id: int` in
  its constructor, and so do `Region` and `Track`: the same defect on the
  multitrack's side. `Automation` becomes one class that is a **value** when it
  is free (built by a script, held by nothing) and a **live view** once it
  belongs to a sequence or an event; the id is the document's to assign. The
  multitrack's own dataclasses follow when the multitrack is held as a handle,
  which is `C60`.

**The steps**, each a commit with both clients in it — the surface is one in
two languages, so neither ships ahead — the books, and `editors/edit_notes`
extended rather than a new example. The number surface is **deleted**, not
kept beside the objects, and every call site is rewritten in the same pass
(`npx pyright` in `clients/python`, `./build.sh && ./test.sh` in
`clients/web`).

- ✅ **C57 — A sequence's structures are objects.**
  - ✅ **C57.0 — The lanes renamed.** Every rename of the inventory above, in
    the crates, the host, both clients, the wire's JSON where a field moves
    (with the session format's migration), the books and the examples — its
    own commit, before any object exists. `clausters.form`, frozen, is not
    touched: its `Track` keeps the name.
    *(Done 2026-10-01, one commit per rename: `EventLane`, `TrackRow` with
    the wire and the widget-level `Multitrack` deleted, `automation`,
    `TakeLane`, `OscMarker`, and `Automation`'s doc comment. The session
    format is 5. Left open then: `at`'s type, above (since done), and the fifth sense of
    "lane" found on the way, in Found by use.)*
  - ✅ **C57.1 — Reading.** `seq.events` with its identity map, `SeqEvent`
    (`at`, its keys, `automation`, `.event`), `at`/`range`/
    iteration on the pattern of `Timeline`'s.
    *(Done 2026-10-01: `SeqEvents` and `SeqAutomation` are the live
    collections, `Automation` is one class that is a value or a held view,
    and the sequence's door reads ids by beat (`ids`) and curves by holder
    (`automation`). A web `SeqEvent` reads its keys with `get`/`has`/`keys`
    and a collection indexes with `item(i)`, where Python indexes.)*
  - ✅ **C57.2 — Writing through the objects.** `seq.events.add` answers a
    `SeqEvent`; `event.at = ...`, `event[key] = ...` and `remove()` are the
    vocabulary's `move`, `set` and `remove`; the curve collections answer
    `Automation`, which loses its constructor id; detaching and reattaching
    across a removal and its undo.
    *(Done 2026-10-01. The number surface is gone in both clients: `add`,
    `remove`, `move`, `set`, `entries`, `get`, `apply` and the six curve
    verbs. A free `Automation` added to a collection becomes the view, and
    the moves between the levels are the sequence collection's
    `to_events(curve)` and `from_events(target)`. The web `SeqEvent` writes a
    key with `set(key, value)`. Reattaching on an undo is the identity map's,
    and is exercised with the history in `C57.3`.)*
  - ✅ **C57.3 — `seq.history`.** The editing context outside `clausters.gui`,
    a script's change as a turn, `with seq.history(label)` as one entry. The
    acceptance is the roll: with it open, a script's change redraws it, is
    heard from the lane, and one Ctrl+Z in the window takes back a whole
    `with` block.
    *(Done 2026-10-01. `Editing` moved to `clausters/history.py`
    (`clients/web/src/history.ts`) beside `UndoHistory`; the web block is
    `seq.history.entry(label, () => ...)`, as `session.use` is the web's
    `with session`. A sequence an editor opens in a context it was handed,
    or a multitrack binds, is claimed by that context, so a script's change
    to a box's notes is the multitrack's turn too. A redone add carries the
    id it was given, so it brings back the same object; an edit that mints
    ids of its own is redone as the state it left, and a block is recorded
    as the states before and after it.)*

### A script plays and holds what the editors do (client arc, phased)

*(Opened 2026-10-01 by the user, with `C57`, from the same session: render a
`Timeline` into a sequence, edit it in the roll, close the window, and play
the result from the client with no GUI. `play` should answer an object that
represents the server transport the lane is loaded on, and everything should
work with the default session, with no `with` a script does not need.)*

`C57` makes what a script holds of a sequence an object; this arc makes the
rest of what the editors do reachable from a script with no window: playing
a sequence and holding a multitrack the way a sequence is held. Each milestone is a commit with both clients in it,
the books, and the existing examples extended.

- ✅ **C58 — `play(seq)` answers a transport.** A sequence sounds only
  through `NotesEditor.play()` (`gui/editing/events.py`): `_NotesPlayback`,
  one per server, loads its event lane and drives it, and nothing outside the
  window reaches it. `play(sequence)` is not one of the free `play`'s kinds.
  - **A transport object.** `TransportView` (`defs/server/transport.py`) is
    "a `Server` addressed through one of its transports": the server's
    `transport_*` methods with the id filled in and `__getattr__` delegating
    the rest, made so a `Timeline` or a GUI playback had something to point
    at (the web client's `transportAt` answers a `Server` the same way). It
    becomes an object of its own whose verbs are the transport's —
    `play`, `pause`, `stop`, `locate`, `loop`, `end`, `state`, and a `wait`
    a script may call or not — and it behaves as a routine does: a live
    session drives it with the same commands, an automated script waits on
    it. The GUI's playbacks and `Timeline.transport` take it too, so there
    is one.
  - **The playback leaves `clausters.gui`.** What `_NotesPlayback` does is
    the client's, not the window's; `NotesEditor` uses it instead of owning
    it. `play(sequence)` loads the lane and answers the transport it is on.
  - **Which transport.** Today each editor's is a constant in
    `clausters-editing` (`MULTITRACK_TRANSPORT` 0, `AUDIO_EDITOR_TRANSPORT`
    1, `NOTES_EDITOR_TRANSPORT` 3), so two plays of two sequences would share
    one. To decide when it is taken: one shared transport for every
    `play(sequence)`, or one handed out per play by an allocator, as node ids
    and buses are (`C55`).
  - **The end.** `wait()` returns when the contents end, with no end mark
    set by hand.
  - **The default session.** `play(sequence)` with no `with` and no server
    works: today `main.resolve_server` raises unless a server was booted, so
    the default session boots one on first use.
  *(Done 2026-10-01, with **one shared transport** — the notes editor's —
  as the user chose: a second `play` gives way to it. `server.transport_at(n)`
  answers a `Transport`, one object per id, with `play`, `pause`, `stop`,
  `locate`, `loop`/`unloop`, `end`, `playing`, `state` and `wait`, and the
  transport's other commands by their own names (`group`, `follow`, `fade`,
  `locate_sample`, `lane_new`, `sched_clear`); the server view it sends
  through is private, and `Timeline.transport` takes the object. Its
  positions are those of what is loaded on it: a sequence's beats, else the
  transport's seconds. The playback is `clausters/seq/playback.py`
  (`src/seq/playback.ts`), shared by `play(sequence)` and the notes editor,
  and a change made through the sequence's objects reaches the lane with or
  without a window. `main.server_or_boot()` (`serverOrBoot()`) is the
  default session's boot. `examples/basics/verbs` plays the rendered
  timeline as a sequence, `examples/transports.py` moved onto the object, and
  `docs/decisions.md` records the revision. In the web client `play` of a
  sequence answers a promise, and `playing()`, `end()`/`setEnd()` are
  methods.)*
- ✅ **C59 — A sequence back in a `Timeline`** *(closed 2026-10-03 without
  being implemented)*. `X3` decided that no
  timeline is rebuilt from its values (`crates/clausters-apps/PLAN.md`):
  `render_events` is the one-way change, and what the roll edits lives in the
  `EventSequence`. Reloading the *sequence* already works — inline in a
  session's `Source`, or as a `.mid`. What is open is a `Timeline` that holds
  the edited sequence, and it is **decided when it is taken**, between:
  - `Timeline.from_sequence`, which contradicts `X3` and would answer a flat
    list of fixed events — no generator, no nesting comes back;
  - an `EventSequence` as an entry of a `Timeline`, played in place as its
    other items are, with nothing rebuilt *(the recommendation)*.
  The reason to want either was playing the sequence from the client; with
  `C58` that is `play(sequence)`, so what is left is placing an edited
  sequence among a `Timeline`'s other entries.

  **Not a case to support** *(the user, 2026-10-03, after it had been built
  once)*: a `Timeline` is a client abstraction that renders to an
  `EventSequence`, the structure shared with the server, and the sequence is
  played by the server's transport. That direction is the whole relation, and
  `C59` should not have been opened. Built as an entry, the sequence made the
  timeline's client-side tree do what a transport's position already does --
  a sequence's beats placed by a client clock, matched per entry, re-read on
  each edit, measured through seconds -- and it played none of the sequence's
  curves. That build never reached `main`, and was discarded. The one thing it surfaced that stands on its own is
  that **no event with automation could be played from the client** except
  through a sequence's lane: that is `C62`.
- ✅ **C60 — The multitrack is held as a handle.** A sequence is a handle
  over the Rust structure: one tree. A `Multitrack` is a mirror —
  `Multitrack`, `Track`, `Region`, `Source` are dataclasses
  (`clausters/multitrack.py`) that cross as JSON (`write`/`read`): two
  trees. The editor's core is already a handle (`MultitrackEditorCore`);
  what a script holds is still the mirror. So `Region` and `Track` take an
  `id: int` in their constructor — the numbers `C57` removes from the
  sequence — `mt.track(id)` and `mt.region(id)` look up by number, and a
  script's change to a track, a region or their automation is no turn the
  editor sees. (A notes region's sequence is already the source table's
  handle, and since `C57.3` the multitrack claims it: a script's edit of
  it is the multitrack's turn, redrawn in the box and undone by its Ctrl+Z.
  The multitrack around it is what is not.)
  - The `C57` model on the multitrack: one tree in Rust; tracks, take lanes,
    regions, sources and automation as live objects with an identity map
    (`mt.tracks.add(...)` answers a `Track`, `region.position = ...`); ids
    the crate assigns; `mt.history(label)` making a script's change a turn.
  - It revises `O10`'s rule in `crates/clausters-document/PLAN.md` ("the
    clients round-trip; they do not hold handles"), whose tension `O12`
    wrote down and answered for the edit, not for the objects. The revision
    is written there in the same commit.
  - After `C57`, which settles the shape on the smaller structure.

  **The rule, written down first** *(the user, 2026-10-03: `O10`'s rule is
  no longer valid — it predates the applications that use the document and
  its history, and moving their logic into Rust, which also serves the
  standalone host, annulled it)*. The sequence had already left it — `X3.2`
  made it a handle and `C57` gave it live objects and an identity map — and
  nothing said so. It is written in `docs/decisions.md` ("The round-trip rule
  is annulled: the applications hold the structures") and under `O10`: the
  applications hold the structures they edit, a client holding one holds a
  handle, and what still crosses by value is data rather than a rule.

  **Decisions:**
  - **Sources stay the session's values.** A source is an entry of the
    session's table, not of the multitrack — the multitrack names it by id
    from a region's window — so holding it as a live object is a handle on
    the *session*, a structure of its own. `Session` keeps its table as it
    is and holds the multitrack's handle; a session handle is not this
    milestone.
  - **What has no identity stays a value**: `Content`, `Fade`, `Tempo`,
    `Meter` and `Span` are read as values and written whole through the
    object that holds them (`region.fade_in = Fade(0.1)`,
    `mt.set_tempo(Tempo(...))`). A `Marker` has an id, so it is a view.
  - **Every write is the crate's vocabulary**, with no new verb: a region's
    place is `PlaceRegion`, its length and window `TrimRegion`, its fades
    `FadeRegion`, a curve's points `SetAutomation`, a marker `SetMarker` /
    `RemoveMarker`, the loop and punch `SetRange`, the maps `SetTempoMap` /
    `SetMeterMap`, which take lane plays `SetActiveTakeLane`; any other field
    of a region, or a region added or removed, is its take lane's
    `SetTakeLane`, and any other field of a track, a take lane or a track's
    curve is `SetTracks`. Both are whole, and cost a copy of what they state
    — the crate's own trade-off for those verbs.
  - **Ids are minted by the crate**, from what the multitrack names
    (`fresh_id`, past its markers too). An id an undo took away may be minted
    again, which is safe: recording any edit drops the redo that could have
    brought the old one back.

**The steps**, each a commit with both clients in it, the books, and the
existing examples rewritten rather than new ones:

- ✅ **C60.1 — The handle.** `clausters_document::multitrack::call_json`,
  the door a handle speaks (reads by id, `apply` answering the inverse, ids
  minted); its C ABI and wasm faces, declared in `docs/bindings.md`; the
  multitrack editor over the shared structure, and `openMultitrack` over a
  handle, as `openNotes` is over a sequence's.
  *(Done 2026-10-03: the door is `clausters_document::multitrack::handle`,
  the C ABI `clausters_document_multitrack_{new,free,call}` and
  `clausters_apps_editing_open_multitrack` (core ABI 79, additive), wasm
  `JsMultitrack` and `JsEditing.openMultitrack`; the editor holds
  `clausters_apps::multitrack::Shared` and `over_json` opens one over a
  handle. Python binds it as `_native.MultitrackHandle` and
  `EditingCore.open_multitrack`; the web wrapper comes with the objects in
  `C60.2`, where the first caller is.)*
- ✅ **C60.2 — The objects.** `Multitrack` over the handle in both clients:
  `mt.tracks`, `track.take_lanes`, `lane.regions`, `track.automation`,
  `region.automation`, `mt.markers` as live collections whose `add` answers
  the object and whose members `remove()`; the fields read from the crate
  and written through the vocabulary above; an identity map; no constructor
  takes an id and no call answers or takes one (`mt.track(id)`,
  `lane.region(id)` go). The dataclass mirror is deleted, not kept beside the
  objects, and every call site is rewritten in the same pass.
- ✅ **C60.3 — `mt.history`.** A script's change through the objects is a
  turn of the multitrack's context — the editor's when one is open, which
  redraws and undoes it — and `with mt.history(label)` makes a block one
  entry. The editor stops writing the multitrack back onto the script's
  objects: there is only the one.

  *(`C60.2` and `C60.3` done 2026-10-03, in one commit, since the editor had
  to move onto the handle the moment the mirror went. `Multitrack` is a
  handle (`_native.MultitrackHandle`, web `JsMultitrack`) with an identity
  map; `Region`, `TakeLane`, `Track` and `Marker` are views with no public
  constructor, and `Tracks`, `TakeLanes`, `Regions`, `Markers` and `Curves`
  the live collections (indexed in Python, `item(i)` in the web client);
  `Automation`'s holder is a sequence or a multitrack through one protocol
  (`_curve`/`_write_curve`/`_remove_curve`). The editing context's
  `script_edit` and `block` take any structure that answers `_apply`,
  `_script_key` and `_forward`: a sequence's block is still its state before
  and after, a multitrack's is the edits made, which an undo walks in
  reverse. `View` takes the objects (`view.track_view(track)`), the editor
  opens over the handle (`open_multitrack`) and syncs no multitrack, and
  `Session` compares by what it writes. The shared vector generator reads
  its multitrack from data with the ids both suites look up, and writes it
  through the handle.)*
- ✅ **C61 — `span` and `selected`, the same two words in every editor**
  *(decided 2026-10-02 by the user: one word names one thing in every case)*.
  **Its context** *(the user, 2026-10-03)*: the editors it was decided for
  are the multitrack, the roll and the audio editor, whose operations act on
  what the hand marks -- not every editor. The points editor took the two
  words as well, with nothing to act on them ("The points editor carries a
  range and a selection it has no use for", `crates/clausters-gui/PLAN.md`), and
  lost them the same day: the three editors' `selected`, `select` and
  `unselect` are the `Marking` mixin's, which the points editor does not
  take. A view has
  two selections, and they are told apart by what they are, not by which
  editor holds them:
  - **`selected`** — with `select(...)` and `unselect()` — is **what the hand
    marked**, the view's state, in the structure's own type: a roll's events
    (`SeqEvent`s, done for the roll in `C58`'s follow-up), a multitrack's
    regions, an audio editor's samples. It is the window's: it enters no
    history, and two windows over one structure each have their own.
  - **`span`** is **the time range** an Alt+drag sweeps: drawn as a band,
    played by `play`, repeated by the loop. It is the **transport's**, since
    it says what sounds — it exists with no window (a sequence played with
    `play(seq)` loops with no roll open), every window over what a transport
    plays draws the one span, and the server's `/transport_loop` is the
    transport's too. Done for a sequence's transport (`t.span`, `t.loop()`,
    `t.unloop()`).
  - In an audio editor the two **coincide** in extent — the frames selected
    are the frames of the range — which is a particular case of the rule, not
    a second rule: `selected` is the samples (the data, with the value band
    of a sweep with height), `span` the interval.
  Done for the multitrack: `editor.transport` is the `Transport` it plays
  on, in seconds, its `span` the band a sweep leaves (drawn from a script
  through the crate's `span` verb) and its loop switch the window's `L`
  (a `/gui_set looping` the host takes as the key); `editor.selected` is
  the held `Region`s, read and set through the host's `selected` prop.
  And for the audio editor: `editor.transport` is the audio editors'
  shared `Transport` in the take's seconds, driven through the crate's
  `span`, `locate` and `play` verbs, and `editor.selected` is a `Segment`
  over `editor.buffer`, setting which sets the span. The value band the
  rule names for a sweep with height is not carried: the audio editor's
  crate never read one, so there was none to keep. `PointsEditor`, not an
  application yet, still keeps the old `editor.selection` dict — written
  under "Found by use". `examples/editors/span_selected` (and its page) is
  the manual check: the three editors' transports, spans and selections,
  step by step.
- ✅ **C62 — An event carries its curves** *(opened 2026-10-03 by the user,
  from `C59`'s review: there was no way to play an event with automation from
  the client; closed 2026-10-04)*. A sequence's curves — a channel's
  automation and a note's own — sounded only on the sequence's own playback,
  the event lane on a transport. An `Event`, a pattern or a routine had no
  curve at all, and `render_events` had none to keep. It is only about playing
  events with automation **from the client**; the server's lane is not touched
  (the user, 2026-10-03).
  - **A curve is part of the event**: `Event(..., automation=[curve])`, so
    whatever plays events — a pattern, a routine, a timeline — plays its
    curves, and `render_events` keeps them as the notes' own. A **channel's**
    curve is a playable of its own (`Automation({"control": "amp",
    "channel": 0}, points).play()`, `stop()`), read by the notes on that
    channel.
  - **Nothing is built on the server.** The note is the plain `/synth_new` it
    always was, and the client sets the controls its curves drive with
    `/node_set`, one value every block, in timed bundles. A control with no
    curve costs nothing, which is what the user asked of the design.
  - **One emitter per server** (`clausters.seq.curves.CurveEmitter`, web
    `seq/curves.ts`, reached as `server.curves`): it keeps what sounds by the
    clock it sounds on, wakes every 50 ms on that clock — a thread outside
    any clock, at once into a score — and sends the instants up to two wakes
    ahead, one bundle per instant holding every curve.
  - **What each value is is the crate's**:
    `clausters_editing::event_curves::window`, bound by both clients
    (`editing_event_curves`). A note's curve wins over its channel's, a bend
    adds the two onto the frequency the note started with, and a channel's
    curve is glided by the lane's own one-pole over `CURVE_LAG`.
  - **A curve reaches a note from its start to its off**, and the note keeps
    the last value through its release: a client is not told when a voice
    ends, and a `/node_set` to a node that is gone ends an offline render.
  - **A channel's curve reaches the notes played on the clock it is played
    on**: each clock is an axis of its own in the emitter.

  **The direction it was opened with was dropped**: an event graph per
  instrument sent with its def, a reader per control added as a slot, a
  private bus each, `/graph_map` naming it, a channel as a graph. A control
  mapped to a bus reads one value a block and a curve is sampled once a
  block, so the reader computed nothing a `/node_set` on the voice does not,
  and its three open points (the channel's slots, a FaustDef written as
  source, the lane on the same graph) went with it. The record, with the
  numbers that sized the emitter, is `docs/decisions.md`, "A played event's
  curves are values the client sends".

  `tests/test_event_curves.py` and the web `tests/event-curves.test.ts` read
  the bundles off an offline score; `examples/basics/verbs` (and its page)
  is the manual check: an event with a swell and a bend, and a channel's fade
  over a phrase.

### The numeric builtins: SuperCollider's vocabulary (client arc, phased)

*Opened 2026-10-09 by the user.* `clausters.builtins` is a port of the value
side of sc3's builtins and has stopped short of it: `blend`, `normalize`, the
random distributions, `clip`/`wrap`/`fold` with two bounds, the windows of the
operator table and the scale conversions are missing, and so are a dozen
operators scsynth's `UnaryOpUGen`/`BinaryOpUGen` have. The arc adds them **in the
shared core**, so a value a client computes and the same operator on the audio
thread are one function, and it settles first what "the same value" means.

**The contract**: a builtin is **one function in the shared core**, which the
real-time server, an offline render and both clients all call, so they share a
formula and, on one platform, the bits. scsynth is the reference for
**semantics** (what `sqrt` of a negative is, what `mod` returns for a negative
divisor), never for rounding: scsynth itself does not agree with itself — its
audio-rate kernels for `sin`, `cos`, `tan`, `log`, `exp`, `tanh` and their
neighbours are SIMD approximations while its control-rate ones call the system
libm, and that libm differs per platform. Nor does the arc rewrite what a
library already gives: where sclang took a function from the C++ libraries, the
core takes it from an established Rust one.

**The same bits across platforms was asked for and then declined** (the user,
2026-10-09), on `C63`'s measurement: one portable libm makes native and wasm
agree, and costs the audio thread too much on the platform that is fastest
today. Native and wasm keep agreeing to an ulp, as `docs/decisions.md`
("Native↔wasm render parity is a tight tolerance") already holds.

**Every change of behaviour is measured before it lands** (the user,
2026-10-09): what moves, by how much, at what cost — a regression is a defect
of the milestone, not a side effect of it.

Measured while opening the arc (2026-10-09):

- **The two clients do not agree today.** Python reaches the core natively
  (the system libm) and the web client through wasm (Rust's own libm). Over
  200 000 arguments the two differ on 1-2% of `sin`/`cos`/`log`/`log2`/`log10`,
  4% of `tanh`, 10% of `exp`/`pow`, 13% of `tan`/`hypot` and 25% of `sinh` —
  so `midicps` or `dbamp` already differs between the clients.
- **Seven operators disagree with scsynth's definitions**, four of them in
  meaning rather than rounding: `sqrt` (scsynth's is signed, `-sqrt(-x)`; ours
  is NaN below zero), `pow` (signed likewise), `log10` (of `abs(x)`), `mod`
  (floored into `[0, b)`; ours truncates); and three in rounding only:
  `cpsoct` (`x/440` against our `x*(1/440)`), `hypot` (`hypotf` against
  `sqrt(a*a+b*b)`) and `recip` (scsynth's SSE reciprocal estimate plus one
  Newton step, which differs between CPU vendors).
- **White noise is not where the two servers differ.** scsynth's Taus88 with
  `frand2` and our xorshift64 measure the same over 4M samples: RMS 0.5773 and
  0.5775 (1/sqrt(3) = 0.57735), spectral flatness 0.9995 both, every band
  within 0.03 dB, lag autocorrelation under 0.002. Porting Taus88 to replay
  scsynth's streams was **declined by the user**: matching a seed adds a second
  generator to a solved problem and opens divergences elsewhere.

- ~~**C63 — One libm for the core.**~~ **Dropped 2026-10-09 by the user, on
  its measurement.** The core's transcendentals through the `libm` crate on
  every target would have made native and wasm one implementation. Per call
  against the system's (glibc 2.43, x86-64), in `f32`: `log` 1.05x, `sin`/`cos`
  1.2x, `exp` 1.4-1.8x, `tan`/`tanh` 2.4-2.8x, `powf` 7.5x, and `exp10f` off a
  correctly rounded result on ~40% of arguments; in `f64` it is at par but for
  `exp` 1.7x, `ln` 1.5x, `log2` 2x and `pow` 4x. With the cheaper routes
  written in (`exp2` for powers of two, `f64` rounded once for `exp10`,
  `tanh` and a positive base's `pow`), the own cost per sample of an operator
  over an audio-rate signal was still 1.5x (`exp`, `midicps`, `dbamp`), 1.7x
  (`sin`), 1.8x (`tanh`) and 3.4x (`pow` with a moving base). The system's
  `f32` functions are correctly rounded and fast, and no pure-Rust library
  matches them. The record is `docs/decisions.md`, "Native↔wasm render parity
  is a tight tolerance". **What it left**, shipped on its own: `EnvGen`
  prepares a segment once instead of every sample, and a fixed-base power is
  one `exp2` — the bent envelope 0.83x, the exponential 0.87x and `linexp`
  0.85x of what they cost, and `bench_math` (`examples/bench.rs`) to measure
  the per-sample transcendentals, which nothing timed before.
- ✅ **C64 — scsynth's semantics for the operators that exist** *(done
  2026-10-09)*. `sqrt` and `pow` signed, `log10` of `|x|`, `mod` floored
  (scsynth's `sc_mod`, its two fast paths ported as written; a zero divisor
  gives 0), `cpsoct` as `x/440`, and `hypot` the libm's (no overflow on the
  squares) once `C63` was dropped. `recip` stays `1/x`: scsynth's SSE estimate
  gives different bits on different CPU vendors. The bitwise edge cases are
  written down as the core's: the `i32` cast saturates (NaN is 0), a shift
  count wraps modulo 32, the right shift is arithmetic. **Measured**: against
  scsynth's own definitions compiled from its headers, all six now agree on
  20 000 of 20 000 arguments (they were 50%, 50%, 75%, 50%, 11% and 17% off).
  No golden render and no example crosses the change — the one `pow` in a
  shipped def is the default's `2 ** x`, a positive base — and the parity
  vectors moved where expected: a `pow` of a negative base that was NaN is a
  value, and one `cpsoct` an ulp. `docs/schemas.md` says which meaning each
  operator has.
- ✅ **C65 — The operators scsynth has and the core does not** *(done
  2026-10-09)*. Unary `bitnot`, `rectwindow`, `hanwindow`, `welwindow`,
  `triwindow`, `ramp`, `scurve`; binary `idiv`, `roundup`, `urshift`,
  `amclip`, `scaleneg`, `firstarg` — appended to the op tables, reached by both
  clients' `builtins`, their graph methods and the per-bin programs. And
  `Clip`/`Wrap`/`Fold(in, lo, hi)`: a `BoundOp` table in the core
  (`apply_bound`, `bound_slice`), three server kinds, `.clip/.wrap/.fold(lo,
  hi)` on a graph node and `clip`/`wrap`/`fold` in `builtins`, over a new C
  door and wasm export (`clausters_core_bound`/`bound`). `distortneg` was left
  out: scsynth defines it and dispatches nothing to it, and sclang has no such
  method. **Measured** against scsynth's definitions from its headers: every
  one agrees on all 24 001 arguments of a sweep, the windows' mixed
  `f32`/`f64` precision included. The header's own `float` `sc_scaleneg` is
  wrong below zero and unused by any kernel; the core takes the kernels' form
  (`docs/decisions.md`, "`scaleneg` is the UGen kernels' form"). The example
  is `C69`'s.
- ✅ **C66 — Random values, named as sclang names them** *(done 2026-10-09)*.
  A `Draw` table in `clausters_core::rng` — `rand`, `rand2`, `rrand`,
  `exprand`, `linrand`, `bilinrand`, `sum3rand`, `coin`, `gauss`, and the
  whole-number `irand`, `irand2`, `irrand` — with `Rng::draw` and
  `Rng::windex` (`wchoose`'s relative weights), behind one C door
  (`clausters_rng_draw`, `clausters_rng_windex`) and two wasm methods. Both
  clients' `Rng` draws by these names, and the module functions draw from the
  context; `choose`/`wchoose` pick from a list. They **replace** `uniform`,
  `next_f64`, `next_below` and `choice` (the patterns, the examples and the
  books moved; a seeded `Pwhite`/`Prand` gives the values it gave). **The
  integers are their own functions** rather than sclang's dispatch on the
  receiver's type: a TypeScript number cannot say whether it was written `10`
  or `10.0`, and the two clients draw by the same calls. In Python
  `clausters.base` exports every draw but `rand`, which would hide its own
  module; the function is `clausters.rand`. **On a signal** the eight random
  operators sclang has (`.rand()`, `.rand2()`, `.linrand()`, `.bilinrand()`,
  `.sum3rand()`, `.coin()`, `.rrand(hi)`, `.exprand(hi)`) compose a new
  `RandOpUGen` carrying the distribution by name, a new value every sample
  from its own stream off the graph's seed walk. The generator is the one the
  server and the clients already shared; replaying scsynth's Taus88 stream was
  declined by the user (see the arc's preamble).
- ✅ **C67 — The numeric functions that are not operators** *(done
  2026-10-09)*. `clausters_core::numeric`: a `Calc` table — `degrad`,
  `raddeg`, `cbrt`, `log1p`, `expm1`, `erf`, `erfc`, `tgamma`, `lgamma`,
  `zapgremlins`, `wrap1`, `fold1`, `even`, `odd`, `graycode`,
  `nextpowerof`/`previouspowerof` (with `nextpoweroftwo`/`nextpowerofthree`
  in the clients), `moddif`, `softround`, `snap`, `lcurve`, `gausscurve`,
  `lg3interp`, `calcfeedback`, `bilin`, `biexp`, `besselj`, `bessely` — and a
  `ScaleCalc` table — `degkey`, `keydeg`, `nearestinscale`, `nearestinlist` —
  each one C door and one wasm export, and named functions in both clients'
  `builtins`. **`f64`**, as sclang computes them: no UGen computes them, so
  there is no `f32` result to match. The special functions come from the
  `libm` crate, never by hand. Two deliberate departures from sclang, both
  recorded where they live: a power maps to itself under `nextpowerof`
  (sclang's `ceil(ln x / ln b)` sends `8.0.nextPowerOfTwo` to 16), and
  `degkey` reads a fractional degree the way the rest of the core does
  (`split_degree`). The divergence the survey found is closed: `exp10` is in
  Python's `builtins` and on both graphs now, and `degree_to_midinote` is in
  Python's `builtins` beside the web client's `degreeToMidinote`.
- ✅ **C68 — Functions over arrays** *(done 2026-10-09)*. In
  `clausters_core::numeric`: `blend` (`Calc::Blend`; two lists blend point by
  point in the clients, the shorter extended cyclically), `blend_at` with
  sclang's read past either end as a `BoundOp` (`clip`, `wrap`, `fold`), a
  `ListOp` table — `normalize`, `normalizesum`, `integrate`, `differentiate`,
  `resamp0`, `resamp1`, `asrandomtable` — and `indexinbetween`/
  `indexofgreaterthan` in the scale table; in `clausters_core::rng`,
  `tablerand` and `scramble`. New doors: `clausters_core_list`,
  `clausters_core_blendat`, `clausters_rng_tablerand`,
  `clausters_rng_scramble` and their wasm faces. Both clients' `builtins`
  name the list functions and the random context draws `tablerand` and
  `scramble`. The name is sclang's `scramble`, not the `shuffle` this entry
  first said: sclang has no `shuffle` (its `perfectShuffle` is a riffle).
- ✅ **C69 — Documentation and the manual check** *(done 2026-10-09)*. The
  builtins pages of both clients' books are their API references, so the
  modules' own headers now name every family in order; the server's operator
  reference (`docs/schemas.md`) and both guides carried each milestone as it
  landed. The manual check is one example in two languages,
  `basics/sc_vocabulary` (`clients/python/examples/basics/sc_vocabulary.py`,
  `clients/web/examples/basics/sc-vocabulary.html`): a lead squared off by a
  signed `pow`, folded between two bounds, pulsed by a Hann window and
  breathed by a per-sample `rand2`, playing a phrase drawn with `scramble`,
  `degkey`, `exprand` and `wchoose` from a seeded session. The audit reads the
  pair as one example (the page's own ending declared, as every offline pair
  declares it); the Python render was run (no NaN, peak 0.19) and the web
  calls draw the same six notes. **Waiting on the ear**: the user listens to
  both.
Out of the arc: the special functions sclang takes from Boost and no
established Rust crate carries (elliptic integrals, Legendre and Laguerre
polynomials, zeta…).

### Patterns: SuperCollider's operators and library (client arc, phased)

*Opened 2026-10-10 by the user, from a survey of sc3 against both clients.* In
sc3 a `Pattern` is an `AbstractObject`: `Pseq([74, 60, 46]) + 2` is a
`Pbinop`, `pat.linlin(...)` a `Pnarop`, and a `Stream` composes the same way
(`UnopStream`, `BinopStream`, `NaropStream`). Here `Pattern` is a bare class
in both clients, so that line raises `TypeError` in Python and has no method
in TypeScript; the library has 10 pattern classes against sc3's 73; and
`AbstractObject` itself carries less than sc3's.

**The contract**: a pattern composes with **the same vocabulary a graph
does** — the same selectors, the same `AbstractObject` methods — and the
value each step yields is computed by the **`clausters.builtins` function of
that name**, so a pattern, a list and a signal answer one operator with one
function in the shared core. The arc adds no numeric rule of its own: a value
a pattern needs that the core does not have (a distribution, a list function)
goes into the core first, under the numeric builtins arc's contract.

**An operator on a pattern is per value; a list function is not an
operator.** `blend`, `linlin`, `clip` and every operator apply to each value a
stream yields, so a pattern has them. `normalize`, `normalizesum`,
`integrate`, `differentiate`, `resamp0`/`resamp1` and `asrandomtable` read a
whole list — a minimum and a maximum, a sum — and a stream may never end, so a
pattern does **not** have them, as in sclang (they are `ArrayedCollection`'s,
not `AbstractFunction`'s). The idiom is `Pseq(normalize([...]))`.

**The defect it closes on the way**: `builtins._is_seq` takes anything with
`__iter__` for a list, and a pattern has one — so `midicps(Pseq([69, 81]))`
reads the pattern whole into a list (and hangs on an endless one), and
`normalize(Pseq(...))` fails inside `_native.list_op` with `object of type
'Pseq' has no len()`.

**"pyramid" already names something else here.** The 750-odd occurrences
across the tree are the **peak pyramid** (`clausters_core::peaks::Pyramid`,
`MultiPyramid`, `JsPyramid`), the min/max/mean-square cache behind every
waveform view; sclang's list function `pyramid` exists nowhere, and sc3 left
it, with its neighbours, as a comment (`sc3/base/builtins.py`: `mirror`,
`mirror1`, `mirror2`, `stutter`, `rotate`, `pyramid`, `pyramidg`, `sputter`).
The prose says "the list function `pyramid`" wherever the peak pyramid is a
possible reading.

**A pattern is a function, as a UGen is** (the user, 2026-10-10): `sine(freq)`
returns the generic `Ugen("Sine", [freq])`, and `pseq([1, 2, 3]) + 60` returns
the generic `Pattern` the same way — lowercase names, the arc's break with
sclang's `Pseq`, which the UGens already made (`sine`, not `SinOsc`); the
decision goes into `docs/decisions.md`. Each pattern is **written as a
generator function under sc3's `@pattern` decorator**, which keeps the
function and its arguments and starts a fresh generator on every iteration: a
call is a reusable description, never a one-shot generator. One `Pattern`
class (with `EventPattern` beside it, chosen by the decorator) replaces one
class per pattern; `Punop`/`Pbinop`/`Pnarop` are generators like the rest; in
TypeScript it is `pattern(function*)`. Nothing outside the tests asks
`isinstance` of a concrete pattern class, so nothing depends on the classes.
**This is possible because no pattern holds state** (surveyed 2026-10-10 over
sc3's 73 classes and both clients' 10: none assigns to itself after it is
built, and both clients copy their items): a walk's position, a state
machine's state, `Pseed`'s seed are each stream's, in the generator's frame,
and a `Pfunc`'s state is its closure's. What an event pattern adds is not
state but the **incoming event**: `Pkey` reads it, `Pchain` composes it,
`Pbind` fills it — sc3's `inval = yield value` — so the decorator passes it
from `C70` on, though `C73e` is its first reader. The proxies (`Pdef`, `Pdefn`,
`Pbindef`, `PatternProxy`) are **out, decided by the user on 2026-10-10**:
they are JITLib's, not the pattern library's, and sc3 never carried them; a
source that changes makes them the one stateful kind, which a `@pattern`
could not be anyway.

**Value pattern and event pattern are the distinction the library is read
by** (the user, 2026-10-10): they differ in what their stream yields — a value
pattern yields values (numbers, lists, anything a key takes), an event pattern
yields `Event`s, and only an event pattern plays. Every class says which it
is, and the ones that can be either (a list or filter pattern over event
patterns, a composition over one) say how they resolve it, which is the rule
`Pseq`/`Prand`/`Pn` already follow: decided when the pattern is built. The
books teach the two kinds before any class.

**The library is organized by family, and each family is a module** (the
user, 2026-10-10), the way the UGens are (`defs/ugens/osc.py`, `filter.py`,
...) and the way sc3 was (`seq/patterns/`): value patterns, random patterns,
list patterns, filter patterns, function patterns, event patterns, time
patterns — `C73`'s phases. A module's header says what its family does and
how it differs from its neighbours, and **every pattern class carries a brief
description of what it yields**, one or two lines in its docstring (TSDoc in
the web client), as every UGen function does (`sine`: "Sine by f64 phase
accumulation, starting at phase 0."). The ten classes that exist today get
theirs in `C70`, and the module split happens there too, before the library
grows into it.

**A pattern is an iterable, in both languages** (the user, 2026-10-10):
`for x in Pseq([1, 2, 3])` in Python, `for (const x of new Pseq([1, 2, 3]))`
in TypeScript (`Pattern` implements `[Symbol.iterator]`), each loop over a
fresh stream; `list(pat)` / `[...pat]` read a finite one whole. Every pattern
the arc adds keeps this, a composed one included, and the books show the loop
as the first way to see what a pattern yields — with an endless one bounded
by the loop (`islice`, a `break`), never read whole.

- ✅ **C70 — A pattern is a function, and composes by operators** *(done
  2026-10-10)*. `pattern` (`seq.pattern(function*)` in TypeScript) builds a
  pattern from a generator function that receives the incoming value first;
  the ten patterns are lowercase functions (`pseq`, `pser`, `prand`, `pwhite`,
  `pseries`, `pgeom`, `pfunc`, `pn`, `pconst`, `pbind`) over one generic
  `Pattern` and `EventPattern`, in family modules (`seq/patterns/`:
  `valuepatterns`, `randompatterns`, `listpatterns`, `filterpatterns`,
  `funcpatterns`, `eventpatterns`, `oppatterns`), each with its description;
  every example, test and book page moved in the same commit. A `pbind` hands
  each key's pattern the event being built. `Pattern` and `Stream` implement
  the `AbstractObject` hooks: `punop`/`pbinop`/`pnarop` and a composed stream
  take one value from each operand per step, compute it with
  `builtins.value_op` (the `UNARY`, `BINARY`, `BOUND` and new `NARY` tables,
  mirrored in TypeScript as `valueOp`) and end with the shortest operand. **An
  event pattern refuses an operator**, where this entry first said it would
  propagate as sc3's did: an event has no arithmetic, so the composition could
  only fail later (`docs/decisions.md`, "A pattern is a function, as a UGen
  is"). A list or dict argument is copied when the pattern is built. Parity:
  `gen-pattern-vectors.py` freezes what each pattern yields, seeded draws
  included, and `pattern-parity.test.ts` builds the same cases. Both books have
  a "Patterns" chapter: the walk, the two kinds, the operators against the list
  functions, writing one.
- ✅ **C71 — `AbstractObject` carries sc3's whole surface, and the builtins
  take a pattern** *(done 2026-10-10)*. The range maps, `clip`/`wrap`/`fold`
  and the eight random operators moved from the UGen graph into the base, and
  the base grew `blend`, `bilin`, `biexp`, `moddif`, `degrad`, `raddeg`,
  `not_` (`not()` in TypeScript), `//` and `~` (`idiv`, `bitnot`), `rint`, the
  named `eq`/`ne` and `bitand`/`bitor`/`bitxor`/`leftshift`/`rightshift`
  (the builtins' names, not the `lshift`/`rshift` this entry first said). A
  pattern and a stream compute each by `value_op`, which now finds the draws
  and any builtin by name. A graph writes `degrad`, `raddeg` and `blend` with
  the operators it has and refuses a value function no UGen computes
  (`moddif`, `cbrt`) by name; a Faust signal or box refuses what it lacks
  through the base's hook (`a Signal has no 'linlin'`). The TypeScript base
  gained the n-ary and reflected hooks (`narop`, `rbinop`) and an internal
  `composeOp` door. **The builtins**: every element-wise builtin given a
  pattern, a stream or a signal answers what that object's method does, over
  its first argument (a binary operator reflects), so `midicps(pseq(...))`,
  `add(2, p)` and `degkey(pseq(...), scale)` are patterns; a list function
  refuses one with the idiom in the message, and `_is_seq` no longer reads a
  composable as a list. **Equality stays out of the operators.** The parity
  vectors gained the new methods, the seeded draws and the builtins over a
  pattern; both books' "Patterns" chapters name the whole vocabulary.
- ✅ **C72 — sclang's list functions left out of `C68`** *(done 2026-10-10)*.
  The core's `ListOp` table grows `mirror`, `mirror1`, `mirror2`, `stutter`,
  `rotate`, `pyramid` and `pyramidsizes`; the length change the entry left open
  is `ListOp::output_len`, which the table already had, now read by a new C
  door, `clausters_core_list_len`, so the Python binding stops computing it
  itself. `pyramid` follows sclang's `_ArrayPyramid` primitive (its ten types
  as runs, `numeric::pyramid_runs`, checked against the primitive's loops run
  by hand), and `pyramidg` splits it by `pyramidsizes` in the clients, which
  is what sclang's own `pyramidg` method builds. **They reshape any items**: the
  clients hand the core the indices and map them back, so `pyramid([pat_a,
  pat_b])` is a list of patterns. `sputter` is `Rng::sputter` in the core (the
  indices, each repeated while a coin of `probability` lands), behind
  `clausters_rng_sputter` and `JsRng.sputter`, and both random contexts draw
  it. All are list functions, and refuse a pattern. The clock parity vectors
  call each function and draw `sputter` from the same stream in both clients.
- ✅ **C73 — The pattern library** *(done 2026-10-10)*. sc3's patterns, phased by family, each one
  a `@pattern` function in both clients with its parity vector, its brief
  description and its kind (value, event, or resolved when built), in its
  family's module. The lists below cite sclang's names; each is written
  lowercase (`Pexprand` is `pexprand`):
  - ✅ **C73a — value and random patterns** *(done 2026-10-10)*: `pexprand`,
    `pbrown`, `pgbrown`, `plprand`, `phprand`, `pmeanrand`, `pbeta`,
    `pcauchy`, `pgauss`, `ppoisson`, `pprob`, `pvalue`. The core's `Draw`
    table grew `lprand`, `hprand`, `meanrand`, `betarand` (sclang's `Pbeta`
    rejection loop), `cauchy` and `poisson`, drawn by both random contexts
    under those names; `pprob` reads the table `asrandomtable` builds. Every
    bound, step and parameter may be a pattern, read one value per step as
    sclang reads them, and `pwhite`, `pseries` and `pgeom` gained that too.
    The walks step with `rand2`, which is what sclang's `xrand2` is on a
    float. Parity: each pattern's seeded walk in both clients, the libm draws
    to the shapes' tolerance.
  - ✅ **C73b — list patterns** *(done 2026-10-10)*: `pxrand`, `pwrand`,
    `pshuffle`, `pslide`, `pwalk`, `place`, `placep` (sc3's name for sclang's
    `Ppatlace`), `ptuple`, `pswitch`, `pswitch1`, `pfsm`, `pdfsm`, each an
    event pattern when its items are (`place`, `ptuple`, `pswitch1` and the
    state machines yield values). `pseq` and `pser` gained sclang's `offset`,
    and `pser` now embeds an item that is a pattern, as sclang's does. A
    `pdfsm` state is a mapping from a signal (or `"default"`) to the next
    state and the item, a dict in Python and an object in TypeScript. The
    parity vectors walk every one, seeded where it draws.
  - ✅ **C73c — filter patterns** *(done 2026-10-10)*: `pcollect`,
    `pselect`, `preject`, `pdrop`, `plen`, `pstutter`, `platch`, `pwhile`,
    `pwrap`, `pclump`, `pflatten`, `pdiff`, `pdelta`, `pdur`, `pgate`,
    `pprorate`, `pavaroh`, `ptrace` and `Pattern.trace`, with `pn`'s `key`.
    The `key` marks the event in place, as sclang's does, so a `pn` that is
    a key of a `pbind` marks the event being built and a `pgate` after it
    reads the mark. A function filter calls `func(value, inval)` when the
    function takes two arguments (`inspect` in Python, `length` in
    TypeScript). `pavaroh` reads with `degkey`. **`Pseed` is left out**,
    decided here: it gives a pattern a seed of its own, which is exactly what
    the random context declines ("no per-pattern seeds",
    `routines-and-clocks.md`); a pattern that must replay its own draws plays
    in its own routine. The parity vectors walk every filter, events
    included through their deltas.
  - ✅ **C73d — function patterns** *(done 2026-10-10)*: `prout` (a generator
    function walked as a pattern), `pfuncn`, `plazy`, `pif`, `pproduct` (its
    function first, as its family has it, `None`/`null` for the lists
    themselves), and `pfunc` now passes the incoming value to a function that
    takes one, as sclang's `Pfunc` does. sc3's `@pattern` decorator shipped
    with `C70`, where every pattern became one. The parity vectors walk each.
  - ✅ **C73e — event and time patterns** *(done 2026-10-10)*: `pkey`,
    `pchain` (sclang's `<>`), `pevent`, `pvoice` (below), `ppar`, `ptime`,
    `pstep`, `pseg`. `ppar` merges in time with a stable order for events
    that fall together, and sets `delta` on the event in place so what a
    source keeps of it survives; `pseg` reads each segment with the core's
    `shape_value`, behind a new door (`clausters_core_shape_value`,
    `shapeValue`). The time patterns read the routine's logical beat, so a
    plain loop holds their first value. `pvoice` shipped as designed below:
    the server realization is two event keys the core's synth render reads
    (`held`, `continues`), the render's ties and slurs come from
    `clausters_core::event::notation::articulation` behind
    `clausters_core_articulation`, and the voice reads one note ahead
    (`docs/decisions.md`, "A voice is notes and their joins, realized by each
    destination"). What a later edit does to the two shapes is open: "An
    edit to a voice's legato or slur does not rewrite the other" in Found by
    use.
    **`pvoice` is sclang's `Pmono` and `PmonoArtic`, as one voice** (the user,
    2026-10-10). sc3 already merged the two into `Pmono(instrument, mapping,
    articulate=False)`: `_mono_on` starts a node, `_mono_set` sets it, and
    with the flag an event whose `sustain < delta` (or a rest) releases it
    so the next one starts again. **The flag is `artic`** (the user,
    2026-10-10, renaming sc3's `articulate`): shorter, and in the patterns'
    own abbreviated style. Its events carry `server` and `node_id`,
    state of a sounding server, and no curves. The name is the exception to
    the lists' sclang spelling because what it yields is **a voice** in the
    sense notation, MIDI and MPE share — a line of notes, the voice of the
    `voice` key — and not the graph slot `crates/clausters-apps/PLAN.md` calls
    a note's voice.

    **Articulation and inflection are the two concepts it is designed by**
    (the user's framing, 2026-10-10, taken from the spoken voice). An
    **articulation** is how distinct notes relate: legato, detached, a slur, a
    tie, the attack marks of `articulations`. An **inflection** is a variation
    inside one note: what `Event.expression` holds (bend, pressure, timbre,
    any control), from the note's start. A change of note is an articulation
    in every abstraction, MPE included: an MPE note keeps the note-on it
    started with and is inflected by its bend, and the next pitch is a new
    note-on. So **every event a `pvoice` yields is a note**, `type: note` like
    any other, and what `pvoice` adds is the **articulation between
    consecutive notes** — legato, or detached when `artic` finds
    `sustain < delta` — written as document data, never as a `node_id`; each
    note's inflections stay its own expression. That makes a `pvoice` render
    into an `EventSequence` like any event pattern, and editable there.

    **Legato is realized by the instrumental abstraction, not written as
    curves.** The same two notes slurred are a slur in a symbolic score;
    overlapping note-ons in a MIDI channel in mono mode; on MPE a new note
    slightly overlapping the last, or a very fast glissando that is the
    previous note's bend; on the server a `set` of the one node the voice
    holds (sclang's `Pmono`, with a control's lag as the glide). Which one is
    the destination's, as X3.11 already makes the per-note curves the
    destination's (`crates/clausters-apps/PLAN.md`), and the rule is one,
    in the core.

    **The key is `legato`, and the document keeps both shapes** (the user,
    2026-10-10). A pattern yields events without ids — the document mints
    them when the events enter an `EventSequence` — so what a `pvoice` writes
    is the key every event already has: `legato >= 1` joins a note to the
    next in the voice, `legato < 1` makes the next re-attack (exactly
    `PmonoArtic`'s `sustain < delta`; in a `pbind`, where each event is its
    own node, the same value only overlaps). The render then writes the
    second shape over the ids it minted: a `tie` where the joined notes share
    a pitch (the notation key that exists) and a slur spanner over each joined
    run's ids, ending on the note that articulates. Each shape is derived from
    the other, so an edit to one recomputes the other and they cannot drift.

    ```python
    v = pvoice("lead", {
        "midinote": pseq([60, 62, 64, 64, 67]),
        "dur": 0.5,
        "legato": pseq([1.0, 1.0, 1.0, 0.6, 0.8]),
    }, artic=True)
    # stream: five notes, no ids; 60-62-64 joined, 64-64 a tie, 67 re-attacks
    v.render_events().data()
    # events 1..5 with their legato, event 3 with "tie": true,
    # and a slur over [1, 2, 3, 4]
    ```

    Where the spanner lives in the document (the apps plan names the
    sequence's list of spanners over event ids for the symbolic score) and its
    shape are the milestone's; the example's spelling is illustrative.
- ✅ **C74 — Documentation and the manual check** *(done 2026-10-10)*. Both
  books have a "Patterns" chapter, written as the arc went: the walk and the
  loop over a pattern, the two kinds, the operators against the list
  functions, the families, writing a pattern with `pattern`, and the
  articulation and inflection a voice is designed by. The manual check is one
  example in two languages, `basics/patterns`
  (`clients/python/examples/basics/patterns.py`,
  `clients/web/examples/basics/patterns.html`): a `pyramid` fed to a `pseq`
  with an operator over it, printed by a plain loop; a `pvoice` whose joined
  notes glide on one synth (a lagged `freq`) and render as ties and slurs; and
  a `pbind` counter-line of `pxrand`, `pstutter` and `pmeanrand` beside it
  under `ppar`, seeded. The audit reads the pair as one (the page's ending
  declared as every offline pair declares it); the Python render was run
  (4.4 s with a half-second tail, peak 0.22) and the page's patterns, ties and slurs were run under
  node and are the script's. **Waiting on the ear**: the user listens to both.

### The client API reform: the GUI element as an object (client arc, phased)

A reform of the client's GUI surface, in two parts: **first the shape of the
objects** (a builder returns a thing, not an anonymous `dict`), **then their
interaction with the audio server** (a widget takes the control it drives).
Both are done **with the host and the wire as they are** — every milestone here
is client-side. Where one of them wants something the host or the server does
not offer, that is named as a limit and left to the GUI/server tracks rather
than smuggled in.

The premise, in one line: a `SynthDef` is an object that builds a JSON AST and
knows how to send itself; `guidef.window()` returns a bare `dict` and knows
nothing, which is why the host had to become the subject of the sentence
(`host.open(tree)`) while every other resource is its own subject
(`sd.send(server)`, `plot(obj, host=None)`). Giving the GUI node the same shape
the def already has removes the asymmetry rather than papering over it.

#### Part 1 — the objects

- ✅ **C39 — `View`: a GUI node is an object that carries a tree** *(done
  2026-08-23)*. Every builder in `clausters.gui.guidef` returns a `View`
  (`clausters.gui.view`) instead of a `dict`. `View` **is a `dict` subclass**, so
  the JSON it produces is byte-identical to today's and neither the wire, the
  host, nor `to_json` changes; what it adds is behaviour: the name index
  (`find`/`names`), `to_json()` and `open()`, with composition by nesting
  unchanged at the call site. The UGen analogy is the one to keep: a `View` is a
  node of an AST that a program builds and then sends, not a live widget — the
  live widget is what `open()` returns.

  ```python
  # The builders compose exactly as they do today; the value is now a View.
  v = window(
      layout(
          knob(name="freq", label="freq", min=110.0, max=880.0, value=220.0),
          slider(name="amp", label="amp", min=0.0, max=1.0, value=0.2),
          flow="col"),
      title="voice")

  v.to_json()      # the same document /gui_def already takes
  w = v.open()     # a live window, on the ambient host
  w["freq"].set(value=440.0)
  ```

  **The bracket is the dict key, not the name.** The plan first asked for
  `View.__getitem__(name)`; that collides head-on with the thing `View` *is* —
  `node["type"]`, `child["id"]` and `node.get("children")` are read all over the
  client and by the host's own id walk, so one bracket cannot mean both. The
  document is addressed by key (`v["min"]`) and the tree by name (`v.find("freq")`,
  `v.names()`). On the **live** side the bracket stays the name (`w["freq"]`),
  where there is no document to collide with — a `WindowHandle` indexes nothing
  else.

  **The name is a client-side index, and it must stop being an id.** The host
  does not read a widget's `name` at all (`to_json` strips it before the document
  goes out; only the *root*'s survives, and there it means "persist this def"),
  so `w["freq"]` is a table the client builds by walking the tree. Two
  consequences landed with it: a **duplicate name in one scope is an error**,
  raised both where the `View` is built and where `GuiHost._register` walks a
  hand-written tree — not the silent last-wins of before, which left the shadowed
  widget drawing and unreachable (the project's recorded stance on silent
  shadowing is `crates/clausters-server/src/osc/server/dispatch.rs`); and a **nested `View` scopes its
  names**, so two sub-views can both hold a `freq` and `v.find("osc1").find("freq")`
  reaches one of them. (Open: whether a flat `"osc1/freq"` path is offered as
  well, and how a `WindowHandle` indexes a nested view — the handle's map is
  still flat, which no tree exercises yet because nothing nests a `window`. It
  will once `view()` lands in C41.)

  **The ambient host, made symmetric with the ambient server.** `open()` with no
  `host=` resolves the way `plot`/`scope` already did, and two adoptions were
  added so that resolution actually finds the host a script booted:
  `GuiHost.boot(adopt_ambient=True)` registers itself when none is registered —
  the mirror of `Server.boot`'s `adopt_default`, first-wins, spelled the same way
  — and `stop()` gives the registration up. `Session.gui()` inherits it through
  the same call. The ambient layer's own owned host (`plot._ambient_host`) boots
  with `adopt_ambient=False`, because it is the fallback and must stay
  replaceable (`scope` reboots it wired to a server).

  Docs: the client book's GUI page opens with the view-opens-itself form and the
  sessions page states the adoption rule; `clausters.gui.view` added to the API
  reference. Examples: `window.py` and `bind.py` (the two smallest, one
  per door — a free-standing `GuiHost().boot()` and a `session.gui()`).
  Tests: `tests/test_view.py`, plus the duplicate-name refusal in
  `tests/test_gui_host.py`. **Not ported to TypeScript yet** — the shape is
  written into `clients/web/PLAN.md`.

- ✅ **C40 — Ids belong to the instance, not to the tree** *(done 2026-08-23)*.
  `GuiHost._register` stamped `child["id"]` **into the caller's dict** and reused
  whatever it found (`if "id" not in child`), so a `View` opened twice handed the
  second instance the first one's widget ids; the host answers a colliding id by
  **skipping the subtree with a warning** (`registry.rs`, `"widget id {id}
  already in use, skipping"`), so the second window drew wrong instead of
  failing. This was the one defect blocking everything above: a def that cannot
  be instanced twice is not a def.

  **Ids were already automatic — what was wrong is where they were written.**
  Nobody spells an id: `alloc_id` draws them from the client's pool and the walk
  hands them out. Stamping them *into the caller's tree* is what turned a
  definition into an instance. And the host cannot take the job over, not even
  with a change: `/gui_def <id> …` takes the id as its argument and `/gui_set`,
  `/gui_free` and `/gui_bind` all address by it, so a host-assigned id would have
  to be reported back and every command would start waiting for a reply. The
  client-side pool is what makes the whole surface fire-and-forget — the same
  reason the audio server does not assign node ids either.

  **The walk copies.** `_register` became `_stamp`, which returns a *copy* of the
  tree with the ids filled in; that copy is what is serialized, and the caller's
  tree is never written into. The plan first asked for an id map in the handle
  keyed by path — that turned out to be bookkeeping for something the copy gives
  for free: every visit builds a fresh node and asks for a fresh id, so node
  identity never enters, and the **same `View` nested twice in one tree** gets two
  id runs exactly as two `open()`s do. The handle keeps only what it already
  kept, `name -> id`.

  ```python
  strip = window(knob(name="gain"), toggle(name="mute"))

  a, b = strip.open(), strip.open()     # two windows, two id runs, one view
  a["gain"].set(value=0.5)              # b is not touched
  ```

  The `View` stays free of ids; an explicit `node(id=…)` is still honoured and is
  then the caller's problem, exactly as an explicit node id is on the server — a
  hand-picked id on a subtree used twice **is** used twice, and the host skips the
  second. The duplicate-name rule from C39 already forces a repeated *named*
  sub-view to be named apart or not named at all, so the handle's name index
  stays unambiguous under this.

  Docs: the `guidef` header and `define`/`open` say "in the document it sends";
  the client book's GUI page gains the two-windows-from-one-view block and the
  sessions page stops telling the reader to read an assigned id back out of the
  tree. Example: `panel.py` opens its panel twice and drives both by the same
  names. Tests: ids read out of the sent JSON, one tree opened twice, and the
  same subtree nested twice (`tests/test_gui_host.py`), plus the two
  `tests/test_gui_ids.py` cases that read ids off the tree.

- ✅ **C46 — The source: the data a view draws is an object, not an index**
  *(done 2026-08-23; numbered past the track's last label so the numbers already
  written here keep their places)*. `signal`'s documentation already named the
  thing — **the source** — and already listed its five carriers for addressable
  samples: `data` (inline JSON), `blob` (an index into the message's trailing OSC
  blobs), `buffer` (a server buffer number), `path` (a mapped file), `cache` (a
  peak pyramid). Choosing among them was the caller's, and `blob=0` was a
  correspondence kept by hand between two places in the program.

  ```python
  sig = source(decaying_sine(8_000, 120.0))

  v = view(label(name="caption", text="..."),
           waveform(name="wave", data=sig),
           title="...", w=720, h=360, flow="col")

  win = v.open()             # no positional blobs: they come out of the tree
  sig.set(other_samples)     # the definition and every open view follow
  ```

  What it settles:

  - **The object picks the carrier**, not the person writing the view: short
    stays inline, long spills to a temp raw-f32 file the host maps. The
    threshold and the spill are `guidef.INLINE_MAX` / `guidef.spill`, which
    `clausters.plot` now takes too — "how large data reaches the host" decided
    once rather than in two places.
  - **One source in two views is one payload and two references** — what
    "interchangeable" meant, said by the program rather than by convention.
  - **`set` is the update door.** A source records the definitions it feeds
    (rewritten so a later `open` sends what it holds now) and the live widgets
    drawing it (`(host, id)`, dropped when the host recycles the widget).

  **The carrier is fixed when the source is made, and that is a finding, not a
  simplification.** The host does not apply a live `path` change: its two doors
  are `/gui_set data` (inline samples only — "the samples are now these") and
  `/gui_set reload` ("they are where they were, and they moved"). So a spilled
  source keeps its own path for life and `set` rewrites that file and re-reads
  it, while an inline one sends the samples. Handing an inline source more than
  `INLINE_MAX` samples raises rather than silently switching carriers under a
  widget that was built around one. A source that *names* samples it does not
  own — a `buffer`, a `cache` — refuses `set` and offers `reload`.

  **What it does not cover.** Only the signal family's samples. The same object
  is the right shape for the other heavy props — a roll's `notes`, a curve's
  `points`, a patcher's `boxes`/`cords`, a score's `display_list` — but those are
  normalized by their builders (`_flat_points`, `_flat_notes`) *before* the node
  exists, so a source there is a change in each builder rather than the one
  expansion point `node` gives for `data`. Written into "Future directions"
  rather than half-done here.

  Docs: the client book's "Where the samples come from" leads with the source and
  keeps the carrier table for naming one by hand. Example: `window.py` drops
  `blob=0` and its positional blob, and gains the redraw — 8000 floats is past
  the inline ceiling, so it spills and the `/gui_def` carries no samples at all.
  Tests: `tests/test_view.py` — the carrier choice, the spill, one source in two
  views, the live push, a freed widget leaving the live ends, the rewrite-and-
  reload of a spilled source, and the two refusals.

- ✅ **C41 — `view()` is the root, and a root with no parent is a window**
  *(done 2026-08-23)*. `window()` is renamed `view()` and the distinction
  "window vs container" becomes positional: a view with a parent is a component,
  a view with no parent is the window. `open()` works on *any* node.

  ```python
  view(layout(knob(a), knob(b)), title="voice").open()   # a titled window
  layout(knob(a), knob(b)).open()                        # a window of two knobs
  knob(a).open()                                         # a window that is a knob
  ```

  **The tradeoff, stated because it is not free**: the *wire* type stays
  `"window"` — `Host::window_defs` keys the renderable document by window-rooted
  def id (`host/mod.rs`, `if node.kind == "window"`), and a non-window root lives
  only in the generic registry and is not drawn as a window. So `GuiHost.open`
  **frames** a non-window root in a `"window"` node client-side, with `hug=True`
  so the frame adds nothing but the OS window the wire needs. The frame is
  invisible: it takes the root id, the content becomes its one child, and the
  handle goes on resolving the tree's names. It is done in `GuiHost.open` rather
  than in `View.open` so the low-level door behaves the same. `view()` is then
  what you write when the window's own properties matter — a title, a size, a
  theme — since those belong to a root nobody frames. `window` stays as an alias
  of `view`.

  **A module named `view` cannot coexist with a builder named `view`.** `View`
  had been given its own `clausters/gui/view.py` in C39; `from clausters.gui
  import view` then resolves to the *submodule*, not the function, and binding
  the name in `__init__` on top of it is a shadowing that depends on import
  order. `View` moved into `guidef.py`, which is where every builder that returns
  one already lives, and the submodule is gone. (`crates/clausters-gui/src/tree.rs` is the
  Rust side of the same job, if a separate module is ever wanted again — the name
  to use is `tree`, not `view`.)

  **`into=` is deferred, and here is why**: there is no wire verb that adds a
  child to a live widget — `/gui_def id json` builds a *whole* tree and
  re-sending an id redefines it, dropping pending edits and reassigning ids. So
  `windowA(into=windowB)` can only be "insert into B's view and redefine B",
  which is correct at build time and lossy at run time. Build-time nesting is
  what C39 already gives (`view(a, b)`); a live `into=` needs a host verb and
  belongs to the GUI track, named there rather than faked here.

  **The editor joins the same shape**, which was listed below as a thing this
  track must not leave behind: `Editor.open`, `open_signal` and `open_pianoroll`
  took the host as a required positional — the last resource that had to be
  handed one. They now default to the ambient host like everything else.

  Docs: the client book's GUI page leads with the root rule and the three
  spellings; the composition page's editor opens with no argument. Examples: the
  32 `gui_*.py` that built a tree now say `view(`, and `bind.py` drops its
  wrapper entirely — one knob is all that window has to show, so the window *is*
  the knob (checked by ear: the bare root still binds and drives the synth).
  Restyling the rest of the examples to `v.open()` is C45's pass, not this one.
  Tests: the frame's shape and invisibility, a lone control opening, and the
  alias (`tests/test_view.py`); the editor's ambient host
  (`tests/test_gui_editor.py`).

#### Part 2 — the GUI and the audio server

- ✅ **C42 — A widget is built from the control it drives** *(done 2026-08-23;
  **corrected the same day**, see below)*. A `knob`, `slider`, `number` or
  `toggle` takes a def's control positionally and reads its **name** — what
  `/node_set` addresses — and its **default**, so the widget and the graph
  cannot disagree about what `"freq"` is and nobody types the name twice.

  ```python
  freq = control("freq", 220.0)
  sd = SynthDef("voice", out(0.0, sine(freq=freq) * 0.2))

  knob(freq, min=110.0, max=880.0)              # name and value, from the control
  slider(sd["amp"], min=0.0, max=1.0, label="level")     # or indexed off the def
  view(*[knob(c, min=0.0, max=1.0) for c in sd.controls]).open()
  ```

  `sd["freq"]`, `fd["cutoff"]` and `gd["mix"]` all give a `ControlInfo`, which is
  the unifying move: a `SynthDef` keeps the `Control` objects its graph
  references (`_controls`, the same first-seen order `spec` walks); a `FaustDef`
  reads its own payload; a `GraphDef` port answers with the targets it drives.

  **The correction, decided by the user the day it shipped: the range does not
  belong to a def.** It first landed as `control(..., min=, max=, step=)` and
  `GraphDef.port(..., min=, max=)`, with the widget reading them. That is wrong
  twice over:

  - **A control is a signal.** It says what value flows into a graph, not how a
    knob should be drawn — and the two names collide outright, because `min`/`max`
    on a signal are the **binary operators** (`freq.min(other)` composes a
    `BinaryOpUGen`). The attributes shadowed the methods for *every* control,
    ranged or not, since one without a range set them to `None`. Nothing in the
    client called them, so no test saw it; TypeScript's compiler refused the
    override outright, which is how it was found.
  - **A GraphDef port is the same category**: a name the server takes any float
    for, declared by hand for the sake of a GUI. It had no range before this
    milestone either, so removing it touches nothing older.

  So `min`/`max` are **spelled on the widget**, and a control that has no range
  of its own says so rather than being drawn over a guess. The one control that
  arrives with a range is a **Faust** parameter, and that is not an exception
  this client makes: `hslider(label, init, min, max, step)` cannot be written
  without one, the compiled DSP reports it back, and `ControlInfo` has carried
  the three fields all along with only that family filling them. Faust's syntax
  showing through, not a range clausters declares.

  **What the host cannot draw, written down rather than faked.** `props::Range`
  is `{value, min, max, label, text_size}`: linear, no step, no curve. A **named
  spec** (`spec="freq"` → 20..20000 *exponential*) was deliberately **not**
  shipped — a spec that silently drew linear would be worse than none. That is
  one entry in `crates/clausters-gui/PLAN.md`, and it survives the correction unchanged:
  it was always about what a *widget* can express.

  The props-parity manifest learned that `control` is **not a prop**: it is a
  *source* of `name`/`value`, so it is a parameter each client spells its own way
  rather than a key on the wire. (That test caught it, which is what it is for.)

  Docs: the defs page gains "A widget is built from the control it drives", the
  GUI page the same section from the widget's side. Example: `bind.py`
  declares `FREQ`/`AMP` once and each widget spells the range it is turned over.
  Tests: `tests/test_control_range.py` — the three families answering one shape,
  a control taking no range at all (and its operators still composing), Faust
  bringing its own, the keyword override and the two refusals.

- ✅ **C43 — The binding is made against the control, not against a widget id**
  *(done 2026-08-23)*. A widget and a def control used to meet only as a string
  typed twice (`win["freq"].bind("/node_set", synth.id, "freq")`), and nothing
  checked that the control existed. A view built from control objects already
  knows which control each widget drives, so the whole surface binds in one verb.

  ```python
  synth = Synth("voice", server=server)

  w = view(knob(freq), slider(amp)).open()
  w.bind(synth)         # one /gui_bind per control widget:
                        # /node_set <synth> <control> <value>
  w.unbind()
  ```

  `knob`/`slider`/`number`/`toggle` keep the control they were built from on the
  node (`View._control`, client-side, never on the wire), the id walk collects
  `widget id -> control name` alongside the names it already collected, and the
  handle carries it — refreshed in place on a redraw, like the names, so a
  rebound window is never wiring ids that recycled. `WindowHandle.controls`
  reports what is there.

  **The name and the control are two different things**, usually spelled the
  same. The widget's `name` is the handle's index; the control name is what the
  server is told. `knob(freq, name="pitch")` binds `pitch` to `freq`, and an
  explicit `name=` is taken out of the props before the control's own is
  applied — which is the collision that showed up the moment the test asked for
  it.

  It is still `/gui_bind` underneath, and the low-level form stays for anything
  that is not a def control (a bus, another widget, an arbitrary address).
  `bind` takes a `Node` or a bare id, and refuses a window where **no** widget
  was built from a control, which can only be a mistake. **Two widgets on one
  control is legal and drifts**: both bind, both set the node, neither is told
  when the other moves, and the host fires an apply rather than a second
  binding. That is the user's inconsistency to make, not the client's to detect;
  it is documented, not guarded.

  Docs: the GUI page's binding section. Example: `bind.py` grew a second
  control (`amp`) precisely so the one verb has more than one thing to wire, and
  binds the panel with `win.bind(synth)`. Tests: in
  `tests/test_control_range.py` — the surface bound in one verb, a widget named
  apart from its control, `unbind`, the empty-window refusal, a node or a bare
  id, and a redraw leaving the window bindable.

- ✅ **C47 — The host this handle did not start: `attach`, and a session that
  takes one** *(done 2026-08-23)*. The question W24 could not port until the
  reference answered it: the page reaches a host by three names (`guiHost()`,
  `newGuiHost()`, `Session.connectGui(url)`), and `connectGui` is a verb this
  client never had. Answering it by renaming the three would have invented a
  fourth rule; the answer is that **the host already had the server's pair, with
  half of it unnamed**. `GuiHost(host, port)` was an attach that did not verify,
  and `boot` was the only verb.

  What landed:

  - **`GuiHost.attach()`**, the peer of `Server.attach()` — verify, connect,
    adopt the ambient registration (`adopt_ambient`, first-wins), own no
    process. `stop` already read ownership off `_process`, so an attached host
    is left standing, windows and all; the verb only had to stop lying about
    having checked. `clausters.launch.gui_is_up` is the probe, the `server_is_up`
    of the visual side: `/gui_query 0` answered by `/gui_info`, which a host
    replies to even for a widget id it does not have.
  - **The probe goes over UDP whatever carrier the handle then uses**, because
    UDP is the one leg the host cannot turn off (`--no-tcp` exists, no
    `--no-udp` does). So it says *the front is bound*, not *your carrier is up* —
    a host started with `--no-tcp` answers the probe and then refuses a
    `transport="tcp"` connection. Written into the docstring rather than
    papered over.
  - **A supplied `interface` skips the verification** (`_own_carrier`), the same
    line `Server.attach` draws: a carrier this module does not know about may
    reach a host that answers no UDP probe.
  - **`Session(server, gui=host)`** — the visual half of taking a `Server` the
    session did not boot. Not a verb: the session already accepts a server
    through the constructor and has no `attach_server`, so the GUI gets the same
    door. `gui()` then returns that host and launches nothing, which is the
    idempotence it already had, stated for a host it was handed.
  - **`Session.connectGui(url)` falls**, and it falls without being replaced:
    it did *connect* and *adopt* in one call, and both halves now exist
    separately and symmetrically with the server's. Recorded for the port in
    `clients/web/PLAN.md` (W24).

  What this does **not** decide, deliberately: whether a host may be remote.
  It may — `GuiHost` is a plain OSC client to any address — but the useful
  topology (host and server together where the screen and the device are, script
  anywhere) is a **bind** question, and the binds are the server's and the
  host's, not this client's. It went to `crates/clausters-gui/PLAN.md` and `PLAN.md`
  instead. Two things would degrade under it and are written down there: the
  `path` carrier of a `Source` (the client writes a temp file the host mmaps —
  one filesystem assumed, so remote means inline-only under the 2 KB ceiling)
  and `--data-dir` (the GuiDef store is the host's).

  Tests: in `tests/test_gui_host.py` — the refusal, the supplied carrier that is
  not probed, the process it does not own, ambient adoption first-wins with
  `stop` giving it up, and a session taking a host it did not boot. Example:
  `examples/panels/attach.py`, which plays both parts in one run (boot, attach a
  second handle with an `IdShare`, a window from each, and the guest letting go
  while both windows stay). Docs: the GUI half of "Several servers, and the one
  you did not start" in `docs/src/sessions.md`, and `attach` named beside `boot`
  in `docs/src/gui.md`.

- ✅ **C44 (analysis, not scheduled) — the inverse direction: a widget inside a
  def**. Faust's model, where `hslider` *is* the control declaration, suggests
  `play(sine(freq=knob(min=110, max=880)))` — the widget coerced into a control
  and its window opened by `play`. Recorded as a direction with a reservation,
  not as work: it inverts the dependency (`defs` would import `gui`, where
  today the arrow runs the other way and deliberately so — the arrangement's
  `gui → form` rule is the precedent), and it autogenerates the control's name,
  which is the one thing `/node_set` addresses by. If it is done, the coercion
  runs in **one direction only** (`knob → Control`, never a `Control` growing a
  widget) and `name=` is mandatory.

  *Closed 2026-11-27, superseded.* What it was after — a window over a def's
  controls that nobody writes by hand — came from the other end: a node's
  generic editor (`edit(node)`, the server's `J12`, in
  `docs/history/plans/server.md`) builds that window from what `/def_query`
  reports for any running node, a SynthDef's, a FaustDef's or a plugin's,
  with each control's range, step, warp and unit declared in the def. No def
  names a widget, so the dependency it would have inverted stays as it was.

- ✅ **C45 — The examples pass: rewritten against the new surface, and organized
  while they are open** *(done 2026-08-24)*. Every milestone in this track
  changed how an example is *written*, and nothing runs them — not CI, not any
  build — so they were rewritten by hand and by eye.

  **The layout, decided here and applied to both clients.** One folder per
  subject, the same set in `clients/python/examples/` and
  `clients/web/examples/`, so a script and its page sit in the same place under
  the same name: `basics/`, `spectral/`, `buffers/`, `transport/`, `io/`,
  `faust/`, and the three that need a display — `panels/` (controls and layout),
  `views/` (reading something) and `editors/` (writing something), plus a
  web-only `components/` for the surface a page has and a script cannot. The
  `gui_` prefix is gone: it was a taxonomy typed into 37 filenames, and it named
  a folder that now exists. Both READMEs and both books' `examples.md` say what
  each folder holds and nothing else — no catalogue, which is the rule.

  **The `gui_` prefix came off the def names too**, where it had stopped naming
  anything (`gui_bind_beep` → `bind_beep`), and `refresh-bin.sh` learned to
  resolve a bare example name through the folders.

  **Restyled to the surface the track built.** The 28 examples that still said
  `gui.open(view(…))` say `view(…).open()` — the one thing C41 explicitly left
  here — and `panels/shell.py`, which typed `"freq"`, `"amp"` and their two
  defaults **three times each** (in the graph, in the widgets, in the value the
  script remembered), now declares two controls and builds the widgets from
  them. That was the last example in the directory still disagreeing with C42.

  **Read as pairs, verb by verb**, which the flat directories had made
  impossible: 19 pairs, 47 scripts with no page, 12 pages with no script. Two
  pairs turned out not to be pairs (`panels/standalone` authors a bundle in one
  client and boots one in the other; `transport/sync`'s page has a playhead the
  script lacks) and both went to `clients/web/PLAN.md` rather than being
  patched. One pair had never matched by name at all — `scope.html` was the page
  of `meters.py` — and the page took its twin's name, which also frees `scope`
  for the port `views/scope.py` still has no page for.

  **`_curve.html` is gone.** A scratch page left behind by the curve work: no
  header comment, no prose, nothing referencing it, two clips queried and
  logged. It was not an example, and an example directory is not where a
  debugging page lives.

  What this milestone deliberately did **not** do: add a catalogue of examples
  to any book, and touch the repository-root `examples/`, which drives the
  server and moves with the server's own track.

#### What this track must not break

- **Non-divergence.** Every milestone here lands in the web client in the same
  commit or leaves `clients/web/PLAN.md` naming the shape the port must follow.
  `View` is a plain object over the same JSON in both languages; the name index,
  the duplicate-name error and the id-per-instance rule are the same rule
  written twice, and if either turns out to be numeric it belongs in
  `clausters-core` instead.
- **The ambient verbs keep their meaning.** `clausters.plot`/`clausters.scope`
  are *verbs that open a window*; `guidef.plot`/`guidef.scope` are *builders
  that return a node*. That collision predates this track and gets worse once
  the builder's return value can also `open()` — one of the two names has to
  give, and this track decides which rather than leaving both.
- ✅ **`Editor` joins the same shape.** `Editor.open(host)` was the one place a
  resource took the host as a required positional; it resolves the ambient host
  like everything else now (landed with C41).
- **`name` means two things and should not.** On a root it is the *persistence*
  name the host stores for `/gui_load`; on a child it is the client's index.
  `define(name)` should carry the first so the prop is left meaning only the
  second — or the two are named apart. Decide it in C39, before either spelling
  spreads.
- **The examples are the acceptance.** 29 of the `gui_*.py` examples address
  widgets by name and one holds a builder's return value; when this track is
  done, the two spellings are one, and the pair of every ported example is read
  side by side, verb by verb.

### The notebook client (`clausters-jupyter`) — moved to the `jupyter` branch

Shipped 2026-08-03/04 and taken off `main` on 2026-08-05. The package worked,
and the reason it left is not the feature but the shape: closing it opened six
hooks in this client and its TypeScript port whose only consumer was the
notebook, and one of them — an undeclared `interface.boot()` reached by
`getattr` inside `Server.boot`, whose implementer starts nothing and answers a
boot with a warning — is wrong enough to want redesigning rather than porting.
Reworking that under a running notebook is the slow way round.

The branch keeps the package, its front end (`clients/web/src/notebook/`), its
tests, its examples and its documentation, plus `ISOLATION.md`: the audit of
what the track put where, what it took back out of `main`, and what each hook
would have to become to return. What stayed here on its own merits is named
there too — the id share, the blob bulk path, per-instance hosts and pools, and
`boot` as an instance method.

## Future milestones (client "C" track, parallel to the "M" track)

Client milestones **with no fixed sequential order**, to be tackled when appropriate (just like the server's "Future milestones M9+" in the `crates/clausters-server/PLAN.md`). They are numbered after the last of the sequential section (C10).

- ✅ **C11 — MIDI interfaces** (moved from C7): complete `_midiinterface` — `MidiNrtInterface`/`MidiScore` writing `.mid`/clip files and `MidiRtInterface` for live output, mapping `Event` → standard channel-voice MIDI, over the same RT/NRT seam the `Server` owns. MIDI lives in the reusable `clausters-midi` crate (MIDI 2.0/UMP), not a Python-only library. Rationale in `docs/decisions.md`.
- ✅ **C12 — Python client packaging (wheels)**: the `clausters` package as a pip-installable wheel bundling the native cdylibs, via a `setuptools` build hook (`setup.py` + `build_native.py`) that runs `cargo build` and stages them; `_libpath.py` gives a shared loader precedence (env override → bundled copy → workspace `target/`). The `clients/python/examples/` split landed here. The Python client's dedicated mdBook (M20) landed alongside.
- ✅ **C13 — Responders (OscFunc/MidiFunc) + general-purpose OSC/MIDI I/O**: the client's **input** path and role as a general MIDI/OSC hub (sclang's `OSCFunc`/`MIDIFunc`) — receive OSC/MIDI from any app on a dedicated demux thread, dispatch to callbacks scheduled on a clock (never blocking it), and emit to the server or other apps. Adds MIDI input to `clausters-midi` and an OSC receive socket client-side; convenience responders turn notes into `/synth_new`. Single global transport pushes on change to `/server_notify` clients.
- ✅ **C14 — Client clock lock to a master server + MIDI timing from OSC time** (client side of M21): `TempoClock.lock_to(server)` / `Session.lock_to_server()` switch the clock to the server's `SampleClockTimebase` (events by `/sched_at`), with graceful fallback to wall-clock OSC time when no master answers. Governing principle: the timing reference is orthogonal to the destination and the default never needs a Clausters server. Named `lock_to` (not `sync`) to avoid colliding with `Server.sync()`. MIDI derives jitter-free ticks from OSC time, never the sample clock. Documented at length in the Python book's timing page.
- ✅ **C15 — Phase alignment: `quant` + joining a shared transport** (pairs with M22): honor `quant` in `TempoClock.play` (snap the start to a beat boundary) and `TempoClock.join_transport(server)` to adopt the server's `/transport_set` grid. Clients sync in beats in plain OSC mode and sample-exact when also `lock_to` a master. Multi-client example lands two clients on the same bar.
- ✅ **C16 — Static timelines + a playhead (random-access, DAW-style transport)**: `seq.timeline` — a `Timeline` (static, editable, sorted `(beat, item)` sequence with random access) and a `Playhead` (play/stop/locate/loop + song position). Items are anything with `play(destination)` (`Event`, raw `OscEvent`/`MidiEvent`); the seekable counterpart to the forward-only routines. The deferred server-broadcast transport landed too: `/transport_play|stop|locate` push to `/server_notify`, and `Playhead.follow_transport` rolls every client's playhead in lockstep — the server broadcasts control, never audio.
- ✅ **C17 — Embedded server as a first-class destination + one self-contained wheel**: `OscEmbedInterface` makes the in-process embedded server just another OSC destination (same bytes as UDP, delivered by function call), and `Session.embed(...)` is the RT factory twin of `nrt`/`live`. The wheel ships client + embedded server + standalone server binary in one `pip install` (no optional extras — extras cannot gate files inside a wheel).
- **C18 (deferred) — cross-platform precise MIDI timing via in-band MIDI 2.0 (client ↔ server)**: decision with the user — do *not* chase OS-specific hardware-timestamp scheduling (ALSA timed queue / CoreMIDI host-time, which `midir` does not expose). Live OS MIDI output stays **best-effort by design**; exact timing already lives in OSC (`/sched_at`) and the NRT/SMF export. The direction worth doing later is a **MIDI 2.0/UMP channel over our own transport** (OSC/UDP/shm, no system MIDI libraries): both ends are ours, so messages can carry sample-accurate timing in-band, feeding the server's existing MIDI actuation. No date.

- ✅ **C19 — Output-less SynthDefs: the def/tree builder must not assume an `Out`** (client side of S9): `SynthDef` now takes graph **roots**, not "outputs" — a root may be a side-effect UGen (`SendReply`/`SendTrig`/`Poll`, disk/buffer writers, self-control), matching what the server already permits. Added the `send_trig`/`send_reply`/`poll` builders; such a synth is a pure sink/observer in the bus analysis.

- ✅ **C20 — Spectral chain builders + shared smoothing windows** (client side of S8): the `fft`/`ifft`/`pv_*` graph builders so a `SynthDef` can build an `FFT`→`PV_*`→`IFFT` chain, plus `Server.u_cmd` for the FFT window swap. The smoothing windows are shared through the FFI (same coefficients the server's `FFT` applies) for binary parity.

- ✅ **C21 — Seam audit: push remaining value/time logic down to the core (pre-W)**: the audit the build strategy calls for before porting — every value/time computation still in Python moved to `clausters-core`/`clausters-ffi` (the beat queue → core `Scheduler`, the sample-clock fit, the seeded RNG, NTP packing, seconds→sample rounding, `quant` snapping, degree→midinote) so the TS port is mechanical. The OSC byte codec stays per-language (documented exception). Follow-up: per-pattern seeds removed in favor of one seedable context (see `docs/decisions.md`).
- ✅ **C22 — Python box API: Faust's box algebra, libraries included**: `clausters.defs.boxes`, the box counterpart of `signals` — Faust's point-free algebra (`seq`/`par`/`split`/`merge`/`rec`, `wire`/`cut`, controls, tables) as lowercase callables emitting box-tree JSON, plus `faust(src, ...)` to compile any Faust expression (and its libraries `fi.`/`os.`/`re.`/`pm.`) into a composable `Box`. Two server fixes came out of it: `CDSPToBoxes` fragment memoization (duplicated stateful fragments were defeating hash-consing) and running the compiler inside `normal_precision` (NRT's FTZ render thread aborted libfaust's interval typing) — both recorded in `docs/decisions.md`.

- ✅ **C34 — Client transport defaults: probe over UDP, commands over TCP** *(done 2026-07-12; pairs with server M25 and GUI host G25; numbered after the arrangement arc's C33)*: `Server.boot` / `Session.live`/`gui` keep the UDP *boot-or-attach* probe (discovery stays zero-config) but connect the command interface over `OscTcpInterface` **by default**; every place a server interface is constructed takes an optional `transport=` (`"tcp"` default, `"udp"`, `"ws"`) so constrained setups can opt down and remote/browser setups opt across — the in-process `OscEmbedInterface`/shm paths are untouched and remain the natural link for a packaged desktop/mobile standalone (no sockets required at all). An oversized send on a UDP interface fails early with a clear error naming TCP, instead of a cryptic OS `EMSGSIZE`. Bulk reads size their chunks from the ceiling `/server_query` advertises — `fetch` moves ~1 MiB per round-trip over a stream transport instead of 1024-sample datagram chunks. The clock-sync pinger stays UDP by design (tiny, latency-sensitive packets, and datagram loss only costs one sample). Docs: the Python book's connection page explains the two roles (UDP finds the server, TCP talks to it).

- ✅ **C35 — The default session + a free-standing `play` (usable without a `Session`)** *(done 2026-07-14)*: the ambient one-liner, sclang-style but contained. One rule governs it — *what does not run in an explicit `Session` runs in the default session* (`clausters.default_session`, the `main` singleton). The default session now holds what were scattered "globals": a default `server` (adopted **first-wins** by a free-standing `Server.boot()`; an explicit `Session` never adopts), an opt-in default clock (created and started on first use), and the random context. `main.resolve_server`/`resolve_clock` are the single resolution — explicit arg → the running routine's session (`current_tt.clock.session`, a new back-reference) → the default session — so isolation holds even for the ambient verb (a play from inside a session resolves *that* session). A free-standing `clausters.play(x)` plays anything (an `Event`, an event `Pbind`, a `Routine`), and every playable's `.play()` takes the same ambient defaults; `Event.play()`/`Pattern.play()` gained optional, ambient-resolving arguments (positional order preserved). Outside a clock a note plays **immediately** (`/synth_new` untimetagged) and self-releases via a bundle at wall-clock now + sustain (tempo 1.0), through the new clockless `Server.send_bundle_after`; inside a routine both stay timetagged at the logical beat. So `Server.boot(); Event().play()` is the whole setup. Docs: getting-started leads with the two-line path, the Sessions page gains a "default session" section; example `examples/basics/hello_note.py`. Follow-up (same arc): each `Session` is now its **own random context** — the RNG root (`seed`/`rng`) moved to a shared `RandomContext` base that both the default session (`Main`) and `Session` extend, and a thread-local `current_session` (set while a session plays/renders or as a `with` block) routes the root of material created outside a routine. So `session.seed(n)` reproduces *that* session independently — seeding one never perturbs another, and material is independent of the order sessions were built in (`main.seed` now governs only the default session). Tests: `tests/test_session_rng.py`. Second follow-up: the shared notion is named — a new `clausters.base.environment.Environment` base (server + `RandomContext`) that **both** the default session (`Main`) and `Session` extend, so `default_session` literally *is* a session (the one used when none is named); the default-only roles (the thread-local execution registry, the resolution authority, the opt-in default clock) stay on `Main`. `isinstance(main, Environment)` and `issubclass(Session, Environment)`.

- ✅ **C36 — The free-standing `plot` (with GUI host G26)** *(done 2026-07-14)*: the visual sibling of C35's `play` — one verb, one **individual window per call**, resolved against the ambient context (the session's GUI host if one is up, else a standalone host `plot` boots lazily with no client leg: plot data reaches the host as a mapped file, so no audio server is involved unless the object needs one). Dispatch by kind: a **def** (`SynthDef`/`FaustDef`/`GraphDef`, with `defs=` carrying a graph's member defs) is rendered by an **ephemeral NRT session** (sent at score time 0, instanced with `controls`, freed at `dur`) and its output plotted, every channel a lane; an **`Env`** renders through the engine's own `EnvGen` (gate-released at its sustain point) so the drawn curve is what the engine plays; a **`Buffer`** is fetched live with its shape and rate; any other **iterable of numbers** (a list, a `Pseq`/`Pwhite`, a stream) is materialized up to `n` and plotted as a sequence with the value axis auto-fitted — the non-normalized-range case. `view="spectrum"` plots the averaged magnitude spectrum (the G26 host analysis). The returned `PlotWindow` retunes the display live (`set(view=…, min="auto", …)`) and closes it. Small data rides inline; anything larger goes through a temp raw-f32 file (removed at exit). Docs: the Sessions page's "Plotting a signal" section; example `examples/views/plotting.py`; a manual smoke step. Tests: `tests/test_plot.py` — dispatch, tree building against a fake host, and the NRT def/env/graph render paths.

- ✅ **C37 — The free-standing `scope`: real-time views of a live bus** *(done 2026-07-16)*: the real-time sibling of C36's `plot` — the three tap-fed instruments the host already carries (the G18 oscilloscope, the G19 phasescope and live spectrum), reachable in one verb. `clausters.scope(bus, view="signal"|"phase"|"spectrum")` resolves the ambient live server (`main.resolve_server`) and the ambient GUI host — the same owned host `plot` uses, here booted **wired to the server** (address + `shm` segment, the native tap read path; an owned host booted leg-less is rebooted wired when a leg is first needed); a `server` handle without a segment fails early with guidance (pass `host=` for an attached or browser host). The tap indices come from a new **client-side tap registry** (`Server.taps`, a `TapAllocator` over the core occupancy map, sized from `ServerOptions.taps` like the bus allocators — S10 spirit: freed runs reuse, double free and exhaustion raise), so two scopes never fight over one ring; the phase view takes a run of **two adjacent** taps for the stereo pair `bus`/`bus + 1`. The verb routes each tap (`/bus_tap`), opens the window and returns a `ScopeWindow` whose `set` retunes the display live and whose `close` releases everything — `/bus_tap … -1`, the registry run, the window. Host side, the `spectrum` widget's `log_freq` grew into `freq_scale` = linear/log/mel/bark through the shared `display_to_hz` geometry (the G20b move; the boolean stays as a legacy alias in parse and `/gui_set`), so the spectroscope's axis matches the spectrogram's and is retunable live. Docs: the Sessions page's "Scoping a live signal" section; example `examples/views/scoping.py`; a manual smoke step. Tests: `tests/test_scope.py` — the tap registry (recycle/adjacent pairs/misuse), per-view tree building and tap release against fake host/server; the host-side scale in the gui crate's widget tests. *(Follow-up: GUI G28 generalized the verb to `channels` consecutive buses — multichannel lanes/overlay, axis rulers, a visible trigger — and its docs to a brief user manual.)*

- ✅ **C54 — A timeline plays what is under the cursor, and an edit reaches the
  pass that is running** *(closed 2026-10-03; opened 2026-09-08 by the user, after hearing a clip
  dragged while the line was about to reach it: "the implementation of the clients' playback system for editable timelines has to be reviewed ... the elements are in a time queue; when the cursor arrives they are there or they are not")*. `seq.timeline` was written for a **static** score
  seeked at its boundaries (`C16`), and it is used by an editor that rewrites it
  **by hand while it plays**. That is the mismatch, and every symptom below is
  one of its three faces rather than three defects.

  **The first question is answered, and the answer is neither of the two it
  offered** *(2026-09-08, from the analysis in `crates/clausters-document/PLAN.md`,
  `O24`)*. It asked whether `Timeline` grows an extent and a time-located wake, or
  whether the multitrack editor gets a **second player** beside it. It gets
  neither, because it should not be scanning a queue in a client at all: **the
  multitrack plays through the server's transport**, where a region is a resident
  reader following `TransportPos` and the position is the engine's. That was
  already the written design for the `standalone` host
  (`docs/architecture.md`, "Playback time in a session: read, never computed")
  and `docs/schemas.md` already names it *"the shape a multitrack needs -- many
  readers, one time"*; what was missing is that the application was not using it.
  So `Timeline` is left exactly as it is for what it was written for -- a bounced
  pattern, an NRT render, an `Automation`, a playhead following a conductor, the
  document round trip -- and the user's reading that it "is not wrong" holds
  without a second implementation of it having to be written anywhere.

  **What that dissolves.** All three faces below, for **audio**: there is no
  queue, so an onset with no extent is not a shape anything depends on; the
  position is the engine's anchored `PiecePosition`, so no edit shifts it; and an
  edit is a node command on a live node, so it lands wherever the transport is
  with nothing re-cued and nothing already sounding cut. The `follow()` re-cue in
  `examples/editors/multitrack` goes away rather than being made correct.

  **What is left of this milestone, and it is the small half: the events.** A
  region of notes has no reader to follow -- it fires voices -- so that half
  keeps a queue, on `/sched_atTransport` (which rides the transport clock and
  waits out a pause), and keeps needing a re-cue, but only on a **locate** and
  over what is live at that position, rather than on every edit. So the question
  *"what is alive at beat b, and how far into each"* survives exactly once, for
  discrete contents, and the shape below is what answers it. The asymmetry that
  entry already decided is the same one: continuous contents enter at the frame
  that corresponds, discrete contents start at the next onset and one already
  gone past is not recovered -- and with the transport holding the continuous
  half, that sentence stops being a compromise and becomes a description of two
  different mechanisms.

  **Where it lives.** Whatever answers it is not written twice: the arrangement
  lives in `crates/clausters-document`, which both clients round-trip and the
  `standalone` host holds, so `W31` is likely a binding rather than a port. The
  transport half needs no such decision -- it is OSC commands, and both clients
  already have the builders (`clausters.defs.server.transport`,
  `clients/web/src/defs/server/transport.ts`).

  **What is there today**, so the work is the difference and not a rewrite.
  `Timeline` is a list of `(beat, item)` kept sorted with `bisect.insort`, with
  `index_at`/`range`/`at` over it; `Playhead._feed` is a generator on the
  `TempoClock` that holds an **index** into that list, sleeps to the next onset
  (`yield wait`), renders (`item.play(destination)`) and steps the index. The
  position in beats is not stored -- it is interpolated from the clock -- and
  `play(at=)`/`locate` throw the pass away and start a fresh `_feed` from
  `index_at(at)`. `clients/web/src/seq/timeline.ts` is the same code in TS.

  **The three faces:**

  - **The queue holds onsets and no extent.** An entry is a beat and an item;
    `Timeline.duration()` is the beat of the *last* item, not where the piece
    ends. So *"is this element under the cursor"* is a question the structure
    cannot answer -- only *"is its onset at or after this beat"*, which is what
    `index_at` is. Hence a clip the line is inside is dropped by every re-cue.
  - **The pass's position is an index into the content.** `add`/`move` re-sort
    the list under a running `_feed`, so an item inserted before the cursor
    shifts it and the pass replays what it just played. A position stored in
    terms of the content moves when the content does.
  - **An edit has no way in.** Nothing reaches a running pass, so a driver's
    only move is to discard it and start another from `position` -- which is
    what `follow()` does in `examples/editors/multitrack`. Between the hand
    picking a clip up and letting it go, the old pass is still playing the old
    list, at the old place.

  **The shape that answers what is left**, over discrete contents: the entry
  carries `(beat, dur, item)`; the pass is located by **time** and, at each wake,
  asks *what is live at this beat and how far into each* rather than walking an
  index; and each item takes that offset -- **discrete contents start at the next
  onset and one already gone past is not recovered** (the asymmetry decided in "A
  pass re-cued from the playhead drops the clip the playhead is inside", Found by
  use, which is this milestone's own reproduction and its acceptance by ear); the
  other half of that asymmetry, continuous contents entering at the frame that
  corresponds, is now the transport's and needs nothing here. Whether this shape
  is `Timeline` grown or a structure beside it is no longer the load-bearing
  question it was: it serves one case rather than the whole of playback, and the
  static uses stay on `Timeline` either way.

  **Acceptance.** With the piece playing in `examples/editors/multitrack`,
  over its **roll** lane: a note region dragged onto the line sounds from its
  next onset when the line reaches it, one dragged away goes quiet, and a locate
  into the middle of one starts it at the next onset inside it rather than
  skipping it whole. Plus a unit test per face, all testable off the clock: an
  item spanning the cursor is live, an `add` before the cursor does not replay,
  and an edit mid-pass is heard without a new pass. **The audio half's acceptance
  moved to `O24`** and is the same sentences over the file lanes -- a clip dragged
  onto the line enters from the frame the line is at -- because there it is the
  transport doing it and not this.

  **Boundaries.** It is `seq.timeline` and the items' `play` seam, not the
  arrangement's object model and not what a static score does today -- nothing
  that plays a bounced pattern, renders offline or follows a conductor may come
  out of this changed in behaviour, which is half of what the first question is
  weighing. Not the
  arrangement and not the host -- the host's half of the same rule shipped
  2026-09-08 ("One cursor, it is the transport's, and the content never moves
  it", `crates/clausters-gui/PLAN.md`), and a run's log confirmed the events and the
  picture are already right when the sound is not. **Both clients, one rule, two
  spellings**: the port is `W31` (`clients/web/PLAN.md`) and lands in the same
  commit.

  **Where it stands, 2026-09-27.** The `Timeline` half shipped in both clients:
  a pass is located by time, every edit reaches the pass that is running, and a
  child follows its entry -- eleven tests each side, and checked live with
  edits from another thread (one onset per note under 4000 edits) and with the
  server's output recorded. What is not done is the by-ear pass over
  `editors/edit_notes`, which waited on the roll's write-back changing every
  note's amplitude (`crates/clausters-apps/PLAN.md`, Found by use, "A roll's
  edit sends every note at its velocity's amplitude") -- fixed 2026-09-27 in
  the host, so the pass can be made. The **multitrack's roll lane** its
  acceptance names does not exist any more -- the multitrack plays audio
  regions only, and a region of notes is the score's road in.

  A timeline on a **server transport** hears an edit too, since 2026-09-27:
  the plan is written again from where the transport stands, rolling or
  paused, from `latency` behind it so an onset already stamped and not yet
  sounded goes back on its sample. The same change made every re-cue -- an
  edit, a locate, a conductor's locate -- keep the releases of what is
  sounding: `sched_clear("transport")` took them with the onsets, and a note
  that was on at a locate never ended. The player keeps what it queued and
  sends those releases back on their own samples. Four tests each side.

  **Closed 2026-10-03 by the user, and the edit half taken out.** What opened
  it is gone: the multitrack plays through the server's transport (`O24`), a
  sequence's notes play on an event lane (`PLAN.md`, `T8`), and the notes
  editor edits an `EventSequence`, which the lane hears from where the
  position is. A `Timeline` is a client abstraction rendered into that
  sequence (`docs/decisions.md`, "A timeline renders to a sequence and holds
  none"), and it is not a live-coding surface, so nothing edits one while it
  plays. Removed in both clients: an edit telling the players of the timeline
  and its ancestors, the pass woken and rejoined after an edit (and the lock
  the editor's thread needed), a child following its entry mid-pass, and the
  re-plan on a transport. Kept, since they are not about edits: the pass
  located by a beat rather than an index, and a re-cue -- a locate, a
  conductor's locate -- sending back the releases of what is sounding. The
  by-ear pass over `editors/edit_notes` does not apply: that window edits the
  sequence, not a timeline.

- ✅ **C55 — One allocation and one applier, in Rust, for every endpoint** *(decided 2026-09-13 by the user, after the standalone host's third copy of the op applier went silent: "if it turns out to be a third implementation, the best would be to take the Python client's implementation and move it to Rust so everyone uses the one and only same one" — and, asked who hands out the numbers, "the allocators to Rust too")*.

  **What is written three times today.** The *numbers* a client allocates — node ids, audio and control buses, buffers — and the *applying* of the instance's `Op`s (a handle table, the encoding to OSC, and what has to wait for what) live once per endpoint:

  - **Python**: `NodeIdAllocator`, `AudioBusAllocator`, `ControlBusAllocator`, `BufferAllocator`, `share_of` (`clausters/base/ids.py`, `defs/node.py`, `defs/bus.py`, `defs/buffer.py`), and `Playback.apply` with `Buffer.from_samples` waiting on the allocation (`gui/editing/playback.py`).
  - **Web**: the same four classes and `shareOf`, plus a **second** scheme in `base/pool.ts` with fixed bases (buses at 64, buffers at 32) that no server stated, and `Playback.apply` with `await Buffer.fromSamples`.
  - **GUI host**: a node window of its own for voices (`voices::ID_BASE`, `docs/decisions.md`), counters from `play::PIECE_NODE` and a session base in `host/instance.rs`, no `Registry` at all — and it was this copy that sent a buffer's fill before its allocation and silenced the piece.

  All of them already stand on the core's `Registry`, `NodeIdPartition` and `graph_*_reserved`; what is repeated is the **policy** over those. And it has drifted: Python reserves **2** output buses by default where the web reserves the **server's output count**, and the page's pools are shaped by constants rather than by the server.

  **The shape.**

  1. ✅ `clausters_core::ids` — `IdShare`, `share_of`, and `IdSpaces`: the four spaces sized from the server (`max_nodes`, audio buses and the outputs below them, control buses, buffers), sliced by a share, the GraphDef windows kept clear, a score's node space unbounded. Allocation exhausts loudly and a release of what was never handed out is refused. The outputs reserved are **the server's output count**, the answer that is a fact rather than a default.
  2. ✅ The C ABI and wasm doors for it, declared in `docs/bindings.md`.
  3. ✅ Python's and the web's allocators become that one object behind their existing surface; `base/pool.ts` is shaped by the server like the rest.
  4. ✅ `clausters_editing::apply` — the applier: the handle table, every `Op` as the messages it is, and the **steps a message has to wait for** (a fill after its allocation's `/done`) stated as data, so no endpoint rederives them. It allocates from an `IdSpaces` it is handed.
  5. ✅ The GUI host allocates from `IdSpaces` and applies through the applier; `host/instance.rs` keeps only the socket and the reply path. The voice window, the monitor's fixed readers and group and the piece's node base are gone: every node the host makes comes from its spaces and returns on `/node_end`, and every reply from either front passes `Host::on_server_reply` first.

     **Who hands out the shares** *(decided 2026-09-13 by the user)*: the launcher. A script that starts a host on its own server keeps share 0 of 2 and gives the host share 1 (`Server.split_share` / `splitShare`, passed as `--id-share 1/2` or the page bridge's `id_share`); a host with no script beside it takes the whole space. Every id already held keeps its number across the split (`IdSpaces::narrow`), and the host's spaces take the server's own shape when its `/server_query` answers (`IdSpaces::reshape`).
  6. ✅ Both clients' `Playback.apply` become that applier plus their own send and await: the applier gets C ABI and wasm doors (declared in `docs/bindings.md`), the `_op_*` methods and the handle tables leave `playback.py` and `playback.ts`, and what is left is sending each step and waiting where a step says to.
  7. ✅ **The page splits its ids once.** The page's shared engine has three allocators and no launcher: the page's `Server`, `pagePools()` and the host `guiHost()` boots all take the whole space. One page-level split — the pools draw from the page server's `IdSpaces`, and the page's host gets the other share through the bridge's `id_share` — so a page, like a script, hands its host a share instead of hoping the spaces do not meet.

  **Acceptance.** No endpoint constructs a `Registry` of its own or states a bus or buffer base; the op-to-OSC encoding exists once; a curve's table in a standalone host, in a script and in a page is filled after its buffer exists by the same stated step; the parity tests and both suites pass.

- ✅ **C56 — The piece's playback control, once, in Rust** *(decided 2026-09-13 by the user, after `C55`: the standalone multitrack has to have the same capabilities as the clients' and in Rust, with no implementation written twice)*.

  **What is still written twice after `C55`.** Once the applier is shared, what decides *how a piece is played* is still the client's `Playback` (`gui/editing/playback.py`, its port in `playback.ts`) on one side and the host's own on the other (`host/instance.rs`, `host/play.rs`):

  - **The default tempo** a piece that states none plays at: the clients pass the bridge's `bpm` to `nodes::plan`, the host passes a constant.
  - **A beat as a sample** for a locate: the clients convert through `gui/transport.py`'s map, the host is handed frames.
  - **The transport verbs** — play, pause, stop (back to the mark), locate, cue (a stopped transport only) — and the messages each is.
  - **When to reconcile**, and the teardown on close.
  - **The meters on a pause**: the clients zero the meter buses (a frozen meter must not claim a level), the host does not.

  **The shape.** A playback object in `clausters-editing` that owns the `Instance`, the `Applier` and the piece's transport state, and answers every verb as steps: `sync(piece, rate, sources)`, `play`, `pause`, `stop(mark)`, `locate(beat)`, `cue(beat)`, `close`, and the meters. The host calls it directly; the clients bind it through the C ABI and wasm, behind the surface they already have (`Playback.play()`, `transport.locate(beat)`), and keep only sending and awaiting.

  **Either route is the same program.** With a client (host → client → server) the client owns the document and plays it through this object; with none (`--session`) the host owns it and plays it through the same object. The host builds a piece only when it owns the document, so a piece is never played twice.

  **What landed.** `clausters_editing::playback::PiecePlayback` (`DEFAULT_BPM`, `sync`, `play`, `pause`, `stop`, `locate`, `cue`, `close`, `meters`, `set_rolling`, the beat/sample conversions), bound as `clausters_editing_playback_*` and `PiecePlayback` in wasm. The host holds it in `host/instance.rs` and cues it from a placed cursor through the piece's tempo map (it used to take the cursor's units as frames); the clients' `Playback` runs its steps and tells its `Transport` what the engine was told (`reported`). The applier's own doors, which only a client's `Playback` used, went with it, and the default tempo every endpoint reads is the crate's (`editing_default_bpm`).

  **Acceptance.** Nothing about playing a piece is decided in `playback.py`, `playback.ts` or `host/instance.rs` beyond sending and awaiting; the default tempo, a locate's sample, a stop's return to the mark and a pause's silent meters are the same in a standalone host, a script and a page, pinned by crate tests and the parity tests.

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

## Future directions: the entries that were done

- ✅ **A timeline of concrete events could play from an event lane**
  *(noted 2026-09-28, closing `PLAN.md` `T8`; closed 2026-10-03 with `C59`,
  not taken)*. A `Timeline` on a transport
  stamps its plan on the transport's clock and re-cues it after every locate
  (`timelines.md`), which is right for what is generated as it plays — a
  pattern, a routine — and is the transport's own work for items that are
  data: events and OSC items. Those could be a lane's data
  (`Timeline.render_events` already makes them a sequence), leaving the plan to
  what only code can say. Whether a timeline splits its items that way, and
  what a mixed one does at a locate, is the design.
  *(Not taken: splitting a timeline's items between a lane and the client's
  plan is the timeline doing the transport's work again, half on each side
  -- what `C59` was closed for. A timeline is rendered whole:
  `render_events` turns it into an `EventSequence`, a pattern's and a
  routine's output included, and that sequence plays on the transport, so no
  timeline is ever mixed at a locate.)*

- ✅ **A clip's body and a composed view edit the same data by two roads**
  *(named 2026-09-02, the half of `C51` that was deliberately not done)*. The
  milestone said "a clip's bodies are then views over structures, not props with
  a parallel edit path", and the dedicated views are — but a clip's own bodies
  are not. Notes drawn on a clip's roll go through `_apply_notes` as a
  `SetMembers` on the tree; the same notes drawn in the composed roll go through
  `NotesDomain` onto the `Timeline`. A curve is the same story with `Configure`.
  Both roads end at the same object and both are one undo order, so nothing is
  broken — what is wrong is that the *rule* for what a note edit means is
  written twice, which is the duplication this whole track exists to remove.

  **Why it was not simply collapsed**, and this is the part that had to be
  decided rather than typed: a leaf's notes and points **are the document's** —
  they are what a save writes and what a reopened piece gets back — while a
  domain writes the client object and leaves the document to be derived again.
  Making the clip body use the domain would take the notes out of the tree's own
  vocabulary, and making the composed roll use `SetMembers` would need a tree to
  be a member of, which is exactly what `edit(timeline)` does not have. So the
  question is which of the two is the arrangement's real model of a track's
  notes — and it is the same question as "`Track` wraps a `Timeline`, so the
  tree has two ways of placing things", below. It converges there, not here.

  **Decided 2026-09-03, with the user: the tree's road wins.** A note is a
  **member with an id**, so `SetMembers` is the real model and the events domain
  is what goes — for a timeline that is part of a composition. The evidence was
  already written down twice and had not been read against this entry:
  `crates/clausters-document/src/intent.rs:188` documents `SetMembers` as *"the
  roll's edit: notes added, moved and removed arrive as the resulting list.
  Members keep their ids, so what survived an edit is still the same"*, and the
  entry below says the outlier is the client's `Track`. What decides it is not
  which road is shorter but what an id **buys**: an edit that survives its
  siblings moving, and the OSC markers, which are un-editable today precisely
  because they are items without nodes.

  **The other direction had been argued here and is now closed.** It ran: a note
  has no identity anywhere the eye can see — five numbers in the host's
  `Vec<Note>`, no widget id, no address on the wire — so the note-box is content
  of a structure rather than a member of the tree, and `_apply_notes`'s
  id-by-index block exists only to keep ids across a payload that carries none.
  That is a true description of the **view** and not of the model: the host
  draws boxes without identity for the same reason it draws a waveform without
  samples, and what the document holds is a separate question. Recording it
  because the argument is a good one and will be made again.

  **So what this entry is waiting on is the entry below**, and it is now a
  design and a typing rather than a decision. Note the one case that is not
  covered by "the tree's road wins": `edit(timeline)` over a **bare** timeline
  has no document to hold members, which is why the domain exists at all — and
  the answer to that is the same one the base class already gives every other
  bare structure (a `History` and no `Document`), so it is part of the design
  below rather than an exception to it.

  *Closed 2026-09-14, superseded.* One of the two roads was `FormEditor`'s
  `_apply_notes` over `clausters.form`'s tree, which went on 2026-09-06, so there
  is one road left: `NotesEditor` over a timeline. The decision it recorded — a
  note is a member with an id — is the multitrack session's to take again, where a
  region's contents are what a lane holds (`crates/clausters-document/PLAN.md`,
  `O21`).

- ✅ **One tempo verb: an extent in either unit, and a shape written in one
  call** *(designed and shipped 2026-08-31, from the user's "compute the tempo
  in seconds and beats" and "add an envelope instead of chaining calls")*.

  **`set_tempo` absorbed `ramp_tempo`**, which is gone with no alias: a step is
  its one-point case and a ramp its two-point case. `set_tempo(2.0)`,
  `set_tempo(2.0, over=8.0)`, `set_tempo(2.0, over=3.0, unit=SECONDS)`,
  `set_tempo(2.0, over=8.0, curve=EXPONENTIAL)`, and an `Env` for the whole
  shape in one call. Same verb, same arguments, same order in the web client.

  **The extent in seconds is closed-form, and generally so.** Every shape is
  written over the segment's normalised position, so `Δt = Δb·K` with `K` a pure
  function of the two tempos and the shape — therefore `Δb = Δt/K`, one
  division, for any shape whose integral is closed. No iteration, no per-shape
  case. Verified: `over = 3 s` gives end beat 6.4921276840, which `secs_at`
  answers as 3.0000000000 s.

  **The shapes are step, linear, exponential and a numeric curvature**, and the
  choice is made by whether a shape *inverts*, not whether it integrates —
  `beats_at` is what a running clock calls on every read. `sin` and `wel`
  integrate in closed form and invert transcendentally, so they are refused by
  name rather than approximated; the curvature knob covers the family they
  belong to and passes through linear at `c = 0`. The curvature's own inverse is
  a safeguarded Newton in the core, affordable because a clock's *now* is
  almost always in the step an envelope ends with. The numbers and the reasoning
  are in `docs/decisions.md`.

  **The envelope is of finite duration**: as many segments as extents, and after
  the last one the tempo it reached holds. A `release_node` or a `loop_node` is
  **refused, not ignored** — those are a gate's ideas and a piece's tempo has no
  gate. Writing N segments in one ordered call also sidesteps the append-only
  blocker for the common case, so a tempo shape no longer waits on the ownership
  decision below.

  **The payload widened once, to seven `f64`** (`CORE_ABI_VERSION` 30):
  `[beats, secs, tempo, shape, end_beats, end_tempo, curvature]`, with `shape`
  now an `Env` shape number rather than a flag. Breaking rather than additive —
  a reader that does not know shape 2 or 5 misreads a segment it can see — and
  seven was chosen over six precisely so it would not widen twice. The unit
  vocabulary (`BEATS`/`SECONDS`) moved down to the binding layer, which is where
  the map reads it; `form.element` re-exports it in both clients rather than
  keeping a second definition.

  **What the parity check turned up, and it is worth keeping**: the bindings
  share a formula, not a libm. `exp`/`ln` are not bit-identical between a native
  libm and wasm's, and the shapes exercise them far more widely than a straight
  ramp — 4 of 189 shape values differ by at most 3 ulp, against 0 of 16 for the
  straight-ramp map. `powf` was removed from the core for it (the geometric ramp
  is `exp(u·ln r)`, the same function for `r > 0`), and the shape parity test
  compares within 4 ulp while every other parity assertion stays exact.

  **The formulas are documented in both clients**, in `clausters.base.time` and
  `src/base/time.ts`: the tempo per shape, `K` per shape, `Δb = Δt/K`, and which
  inverses are closed.

- ✅ **The mapping exists and is private to the `Editor`, so every example that
  plays writes a worse one** *(named 2026-08-30 by the user, from
  `examples/editors/pianoroll` in both clients — first as "nothing maps a drawn
  structure onto something that sounds", then narrowed the same day by reading
  what `Timeline`, `Playhead` and `Editor` already do)*.

  **What already works, and was the part that was missing from the question.** A
  `Timeline` holds items at beats and a `Playhead` plays it: the feeder walks the
  entries in order and calls `item.play(destination)` at each one's beat, with
  **no notion of a voice anywhere** — two `Event`s on the same beat both sound,
  each carrying its own `sustain`, so overlapping notes are two synths with their
  own releases. It seeks (`play(at=…)`, `locate`, `loop`), it reports `position`,
  `playing` and `finished`, and it follows the server's transport. The
  arrangement's own path is built on exactly that: `Editor.render` flattens the
  tree to absolute beats and plays it through a `Playhead`, and `Editor._apply_notes`
  rebuilds a roll's `"notes"` payload onto the element's `Timeline` as `Event`s,
  keeping the OSC/MIDI items that share it.

  **So the gap is not the mapping, it is that only the editor has it**, and it is
  three concrete things:

  - `session.play` takes an event pattern (`pattern.play(clock, server, quant)`).
    A `Timeline` has no `play`, and nothing in the session hands back a
    `Playhead`, so playing one means building the transport by hand.
  - the conversion from a roll's flat quintuples to a `Timeline` of `Event`s is
    `Editor._apply_notes`, private and reachable only through an arrangement. A
    script that opens a bare `pianoroll` has to write it again.
  - **`Ppar` and `Pmono` do not exist**, and are a separate question from the two
    above: they are pattern-side, and a pattern is serial by construction. They
    are named here so the two do not get confused again — the roll does not need
    them, and a `Pbind` is what makes the example monophonic.

  **What the example is doing, and why that is a choice.** It sorts the notes by
  onset, gives each event the distance to the next one and plays a single
  `Pbind`, which is why two notes drawn on top of each other are heard in
  succession. The same notes as a `Timeline` of `Event`s under a `Playhead` would
  have been polyphonic and seekable with no new machinery. The restriction is the
  example's, not the layer's.

  **What is undecided** is the shape of the public verb, and only that: a
  `session.play` that accepts a timeline, a `Timeline.play(destination, clock)`
  that returns its playhead, or a constructor (`Timeline.from_notes`) that takes
  what a roll sends — plus whether the pattern catalog grows `Ppar`/`Pmono` at
  all. Whichever it is, it is one decision for both clients, and the timeline is
  the candidate for the source of truth because it is the only flat structure the
  client has.

  **Related:** "A roll that sounds shows no cursor, and what can drive the line
  is a `Playhead`" (`crates/clausters-gui/PLAN.md`, Future directions) is the same
  question seen from the view.

  *Re-read 2026-09-14.* `Editor.render` and `Editor._apply_notes` were
  `FormEditor`'s and went with it, so the mapping is not "the editor's" any more:
  what turns a roll's notes into a `Timeline` is `NotesEditor`'s, still private
  (`gui/editing/events.py`). The gap stands as written: `Timeline` has no `play`
  (a `Playhead` does), `session.play` takes a pattern only, `Ppar`/`Pmono` do not
  exist, and `editors/pianoroll` still plays a monophonic `Pbind`.

  *Re-read 2026-09-18, after the tempo entry's phases.* The verb is answered:
  a `Timeline` plays itself (`Timeline.play`, and `clausters.play(timeline)`),
  seeks and reports its position, and there is no `Playhead` left to hand
  back. What stands is the other two points -- the roll's notes to a
  `Timeline` are still `NotesEditor`'s and private, and `Ppar`/`Pmono` still do
  not exist -- and `editors/pianoroll` still plays a monophonic `Pbind`.

  *Re-read 2026-10-10, after the patterns arc.* `ppar` and `pvoice` (sclang's
  `Pmono`) exist (`C73e`), so the pattern-side half is answered; the roll's
  notes to a `Timeline` are still `NotesEditor`'s and private.

  *Closed 2026-10-16, re-reading the roadmap.* What was left is answered by
  the notes editor's playback moving into the shared crate
  (`clausters_editing::notes_playback`, `crates/clausters-apps/PLAN.md`
  `X3`): a roll's notes are an `EventSequence`, and `clausters.play` of one
  (`play` in the web client) loads it as an event lane on a transport of its
  own -- polyphonic, seekable, the same steps the editor runs. Nothing is
  private to an editor any more, and `editors/pianoroll` went with the bare
  `pianoroll` builder (`crates/clausters-apps/PLAN.md`, "A roll with no
  sequence: whether the bare `pianoroll` stays").

- ✅ **A tempo map and an automation are one structure read two ways** *(a
  design, worked out with the user on 2026-09-01 while settling where a tempo
  map lives; read with the entry below, which is the same question from the
  drawing side)*. Tempo is a **parameter** of a composition, and this system
  now has four representations of "a value over time": `Env` (segment durations
  with a release node, what `EnvGen` consumes), the drawn `(t, v, shape,
  curve)` points the wire speaks, `Automation` (an `Env` plus a placement,
  discretized into a control buffer), and `TempoMap` (breakpoints with a shape
  and an end tempo). Four spellings of one shape.

  **What makes tempo look special is not its data.** Every other parameter is
  `value(t)`, read *against* the time axis; tempo is `T(b)` where `b` is
  defined *by* `T`. That self-reference is where all three of its peculiarities
  come from — it caches the integral `M(b)`, which no other parameter needs; it
  must **invert**, since `beats_at` is on a running clock's read path, which is
  why `sin` and `wel` are refused though they integrate in closed form; and it
  cannot be a placed node, since placing is in beats. None of that is in the
  breakpoints.

  So the shape: **one structure — breakpoints with shapes — and two readings**.
  Read as a *value* it is sampled into a control buffer (an `Automation`); read
  as the *axis* it is integrated and inverted (a `TempoMap`). The restricted
  shape alphabet then sits where it belongs, on the reading rather than on the
  data: the same curve is legal for a filter sweep and refused for a tempo, and
  `Shape::from_parts` already refuses exactly that way. `envshape` is the
  segment math both would share and already exists.

  What it would buy, in order of weight: a score's tempo marking and an
  arrangement's tempo lane become one type (a *rit.* over four bars **is**
  breakpoints with a shape), so the notation track does not reimplement it;
  the entry below closes, since `Env` stops being asked to be a storage format
  and goes back to being what the server consumes; and one editor draws and
  edits both.

  Two things to measure rather than assume. `beats_at` is on the read path, so
  if the stored form is breakpoints and the integral is derived, every edit
  rebuilds it — a prefix sum of closed forms, cheap, but it wants a number. And
  the name `Curve` is **taken** inside `tempomap.rs` for the shape *between*
  two breakpoints; the whole-list type needs its own, which is the kind of
  decision that ends up in three books, so it is not made here.

  **Narrowed and done** *(2026-09-01, by the user: "the implementations of the
  same operations have to be unified, parts, but `Env` and `EnvGen` must not
  change")*. The unified *type* above is more than the problem needs and is not
  being built. What was actually duplicated is one function and one number:
  `warp::curve_terms` and `tempomap::curvature_terms` computed the same bend
  coefficients `(a, lo + a, e^c)` from the same algebra, each beside its own
  copy of sclang's `0.001` flatness threshold. A bend is a bend whether it
  bends a filter sweep or an accelerando.

  It is one formula now, and **still two precisions**, which is the part that
  had to be measured rather than assumed: `warp` computes in f32 because its
  results equal the server's `RangeMapUGen` bit for bit, and the tempo map in
  f64 because it inverts off the audio thread. Computing in f64 and rounding
  does **not** reproduce the f32 answer — 751 thousand of 1.59 million triples
  differ, by up to 6.1e-5 — so a shared f64 implementation would have moved
  what the server plays. A macro generates the one formula at each width, and
  the threshold comparison stays in the caller's own precision, since `0.001`
  as an f32 is not `0.001` as an f64. `clock-vectors.json` regenerated
  byte-identical, which is the proof nothing moved.

  A bug rode along: `Shape::Curvature(0.0)` is constructible by hand and
  divided by `1 - e^0`. The shared terms answer `None` there, and both the
  tempo and its integral fall back to the linear shape — together, or they
  would describe different curves.

  `Env` and `EnvGen` were not touched and are not in the way of any of it.

- ✅ **A drawn curve is a list of points, and `Env` is an envelope for `EnvGen`**
  *(named 2026-08-30 by the user, sizing what a general curve editor would need)*.
  The two are not two spellings of one thing, and the axis is what separates
  them. `Env` holds `levels`, segment `times` as **durations** (one fewer than
  the levels) and a curve each, plus `release_node`/`loop_node`: it is a
  *dynamic* envelope, whose contract is `EnvGen`'s — it sustains while the gate
  is held. A curve on a timeline is **absolute** — `(t, v, shape, curve)` per
  break-point — and has no sustain and no loop to speak of. `env_to_points` /
  `points_to_env` therefore convert rather than repack, and the conversion is
  **lossy in one direction**: `release_node` and `loop_node` have nowhere to go,
  and the last point carries a linear placeholder no segment uses.

  **The wire already speaks points**: the `"points"` edit-back is `t v shape
  curve` per break-point and the `bpf` prop takes the same. The only thing that
  insists on `Env` is the client, in `Automation`, which keeps one so it can
  discretize it into a control buffer.

  **And `Automation` holds two things at once**: the curve (the data) and its
  placement with its targets (a beat, `(node, control)` pairs, `play` as a
  timeline item). That is why a curve cannot be edited without an arrangement —
  the only object that owns one is also a placement.

  The direction: the break-point list is the curve editor's model, `Env` stays
  what `EnvGen` plays, and `Automation` is the placement of a curve on targets.
  **What is open** is whether the point list becomes a named type in both
  clients or stays the flat list the wire uses, whether `Env` keeps a round trip
  at all or only `points_to_env` at render time, and what a drawn curve would do
  if it ever needed a sustain — the one thing `Env` says that points cannot.
  **Related:** "The mapping exists and is private to the `Editor`" — this is the
  same question for the third data kind.

  *Re-read 2026-09-14: half answered.* A piece's curves are a point list with a
  target and a name now — `Automation` in `clausters.multitrack` and its web twin,
  the session's own type — so "whether the point list becomes a named type in
  both clients" is yes, for a piece. What is still open is
  `clausters.seq.automation.Automation`, which keeps an `Env` and discretizes it
  with `/buffer_gen "env"`: whether it takes the points too, and what a drawn
  curve does if it ever needs a sustain.

  **Answered 2026-09-20**, with the entry above ("`seq.Automation` is three
  things fused"), and all three open questions went the same way once the class
  came apart. The point list **is** a named type in both clients — `Bpf`, beside
  `Env` in `defs/ugens`, and it takes the shape *names* `Env` takes rather than
  the wire's numbers. `Env` **keeps the round trip**, in both directions and as
  the seam itself (`to_points`/`set_points` on each side, `env_to_points` /
  `points_to_env` between them), which is what lets `env_gen`, `plot` and
  `edit` take either without asking which they hold. And a drawn curve that
  needs a sustain **has one**: `Bpf` carries `release_node`/`loop_node` as
  indices into its *points*, and `to_env` shifts them across the leading `hold`
  a drawn initial delay becomes — so the conversion this entry called "lossy in
  one direction" no longer is. What made all of it possible is that
  `seq.Automation` was removed rather than reconciled: the placement it held was
  the thing insisting on an `Env`, and the multitrack owns that placement now.

- ✅ **`Track` wraps a `Timeline`, so the tree has two ways of placing things**
  *(named 2026-08-30 by the user: a track is a restricted `Aggregate`, and the
  timeline is not the tree)*. An `Aggregate` places members by offset; a
  `Timeline` places items by beat; `Track` is an `Element` that wraps one, so
  both mechanisms live in the same tree and the editor has to ask which it is
  looking at, at every node. The visible consequence is `_editable_timeline`,
  which answers **only** for an element wrapping a `Timeline`: a `Sequence` of
  `Clang`s — musically the same thing — draws in a roll and cannot be edited.
  Editability depends on what the element wrapped, not on what it is.

  **The document crate is already written for the other model.** Its header says
  the tree stays general and that a lane is a *projection* ("there is no lane
  here"); its `SetMembers` intent is documented as "the roll's edit: notes added,
  moved and removed arrive as the resulting list. Members keep their ids". So the
  document already thinks a roll's notes are members of an aggregate, with
  identity — the outlier is the client's `Track`, which keeps them as timeline
  items with no node.

  What it would give, beyond removing the second mechanism: every note gets an
  id, which is what makes an edit survive its siblings moving; and so do the OSC
  markers, which are un-editable today *because* they are items without nodes.
  What `Timeline` keeps is the role it already has everywhere else — the flat,
  playable projection anything flattens to (`Element.to_timeline`), not a
  container in the tree.

  **The direction is decided (2026-09-03, with the user): a track's notes are
  members with ids, and `Track` stops wrapping a `Timeline`.** What made it
  decidable was putting the note-box and the clip-box side by side under one
  geometry (`host/placement.rs`, and `host/bands.rs` for the vertical): once
  every editing and positioning action is written once for both, the one place
  the two boxes genuinely differ is **identity** — a clip reparents when it
  changes lane and a note only changes a number — and that is a fact about the
  model, which is what this entry has to settle. The full argument, including
  the reading that lost, is in "A clip's body and a composed view edit the same
  data by two roads" above.

  **What is open is now design and typing, not the direction**: where the
  timeline's own verbs land once a track is an aggregate (`quantize`,
  `from_pattern`, random access, the `Playhead` scan — flatten-then-play already
  covers the last), how it meets the crate's open decision on member identity,
  what a **bare** `edit(timeline)` is once notes are members (the base class
  already says a bare structure has a `History` and no `Document`, so this is
  where that lands), and that it is the arrangement model in both clients plus
  the bridge that writes the document. **Related:** "Two views of one
  arrangement keep two histories" (Found by use) — a note with no id is also a
  note a history cannot name.

  *Closed 2026-09-14, withdrawn.* `clausters.form`, where `Track` and the tree
  live, is frozen and takes no new work, and the multitrack's model is no longer
  that tree: it is the session's tracks, lanes and regions in
  `crates/clausters-document`. Which model a note's edit belongs to is answered
  there, by a region's contents, and not by typing `form`.

- ✅ **The intents an edit projects were collected and nobody read one**
  *(found 2026-09-12; collapsed the same day)*. `Editing.moved` appended an
  intent per edit and `turn` worked out a `whole` bit from the list, and both
  went to `adopt` — which every implementation ignored. The seam was for
  adopting a placement or a length as a **prop** so a foreign edit would not
  cost a redefine, and the reason it died is not only that `publish` stopped
  sending differences: **what `adopt` does is already props**, one `_resync`
  per widget and one acknowledgement, never a redefine. The intents would only
  have narrowed *which* widgets — a micro-optimization with nothing asking for
  it. So `moved` is `changed`, `adopt` takes nothing, and the page's `moved` cast
  (`moved as unknown as Intent`) went with it — a cast that was there because
  the type never fitted, which is its own evidence.

- ✅ **A box entered from a piece got its own `Application`, and the reason it
  could not share one was a defect** *(found 2026-09-12; fixed the same day)*.
  `MultitrackEditor.enter` passed `context=` and not `app=`, so every entered box
  built a window set of its own.

  **What blocked sharing was the `Echo`, and it was on the wrong object.** It
  lived on the `Application` — "one per application, not one per editor: it
  answers a host, and there is one host" — which confuses *who you talk to* with
  *what state the conversation has*. The crate is explicit that a `Conversation`
  is **one view's** end: the floor rises when the version moved and no event of
  *this* view moved it. Two editors sharing one echo therefore each answer for
  the other, and a gesture made against a picture the neighbouring window had
  already changed finds `version == applied` and is **accepted** — the floor
  silenced, which is the whole of what it is for. Nothing in the product shared
  an application yet, so it had never bitten; entering a box would have been the
  first time.

  The echo is the editor's now, in both clients; the application keeps the host
  and hands it to each editor's echo as it adopts one. `enter` passes `app=`, so
  a piece and the boxes entered out of it are one window set — one host, one id
  space, one undo walk — with a floor each. Held by a test in both clients that
  was checked by making the echo shared again and watching it fail.

  **And the by-eye check of it found the real one**, which is the entry below:
  the undo order was blocked by any box whose window had been closed.

- ✅ **The session format was restated in both clients, and it had already
  drifted** *(found and fixed 2026-09-12)*. `O31` moved the crate's
  `session::FORMAT` to 2 — `Location::Segments` is a tagged variant an older
  reader must fail on rather than misread, which is the one thing the counter is
  for — and neither client moved. A session built and written by a client was
  stamped 1 while the crate stamps 2, so a file carrying a joined source told an
  older build it was safe to read.

  **The number stays a literal in both, and that is the decision.** Reading it
  from the crate was tried and gives the wrong shape: a `Session` is plain data,
  nothing else in `clausters.multitrack` opens the library and nothing in
  `multitrack.ts` loads the core, so binding it would make *writing a session*
  need a native load — an `await loadCore()` on a page that has never needed one.
  What keeps the two literals the crate's is a **test in each client** that asks
  the new door and compares (`test_the_session_format_constant_is_the_crates`,
  and its twin in `document-parity.test.ts`), which is exactly the check that did
  not exist. Both were verified by setting the constant back to 1 and watching
  them fail.

  The door is `clausters_session_format` / `sessionFormat`, core ABI **v55**. A
  session **read** keeps the number it was written with, so an old file
  round-trips unpromoted.

- ✅ **Four readers the crate exported and nobody called** *(found and fixed
  2026-09-12)*. `clausters_multitrack_picture`, `_read`, `_read_points` and
  `_read_rows` were the doors before `O26` and `O27`; the view is
  `clausters_editing_multitrack_props` now and the reading is
  `clausters_editing_intake`. `O29` deleted the page's wrappers, this client's
  four went in the sweep that found this, and the four **C ABI and wasm exports**
  are gone too (core ABI **v55**, breaking) along with their rows in
  `docs/bindings.md`. Nothing called them: both clients moved off them at `O29`
  and the standalone host links the crate in Rust rather than through the ABI.

  A door that answers half of what its replacement answers is a door that invites
  the wrong call — `picture` is the first half of what `props` says — which is
  why they were removed rather than left with a note. **Found while doing it**:
  the first cut took `mixer_defs` and `multitrack_plan` with them, because the
  four are interleaved with those in `clausters-core-web`; `tests/bindings.rs`
  caught it immediately, which is what that test is for.

- ✅ **Nothing on this side checked the builders against the server's catalog**
  *(found 2026-09-12, when a refreshed parity vector failed the page's check;
  fixed the same day)*. `test_ugen_catalog_matches_the_python_callables` existed
  and contrasted every signature against `/ugen_query` — but a kind with **no**
  callable was skipped in one line (`if fn is None ... continue`), and a builder
  that was never written has no signature to disagree with. So the one drift
  that matters most was the one drift it could not see, and `Meter` reached the
  server (the meter strip) with neither client able to write it. The skip is an
  assertion now, against a declared `_NO_CALLABLE` list held exact both ways —
  the same seven operators the page excuses, and an entry that grows a builder
  has to leave the list. Checked by breaking it: renaming the kind `meter` builds
  fails the test with the kind's name in the message.

- ✅ **The client's log had no port, so the page said nothing at all** *(found
  and fixed 2026-09-12; the entry is in `clients/web/PLAN.md`, "The editing path
  said nothing in the page")*. This side gained `clausters.log.unwatch` out of
  it: the page needed a way to leave a test as it found it and Python had no such
  verb, so it grew one rather than the two surfaces differing by one. The areas,
  the doors and the nesting rule are now tested on both sides (`test_log.py` and
  its twin), which they never were.

- ✅ **A box closed blocked the piece's whole undo order** *(found by use
  2026-09-12 by the user, editing `examples/editors/edit_multitrack.py` by hand;
  fixed the same day, with the user)*. Enter a box, draw in it, close it, and
  `Ctrl`+`Z` in the piece answered *"refused: draw the samples: that edit belongs
  to a window that is not open"* — and then answered it again, forever: a refused
  step puts the cursor back, so the entry stayed on top and **every edit the
  piece had made behind it was unreachable**. Not one step missing; the pile
  blocked.

  **The conflict was one of scope, and the user named it as one.** A pile is
  ordered and global to an editing context, while *who could apply an entry* was
  a **view** — and views come and go. An ordered stack cannot hold entries that
  are only sometimes appliable. The crate had it right all along: `history.walk`
  routes legs by **structure identity**, and it was this client that went looking
  for the applier among `views()`.

  So the participants are structures, not views: `Editing.identity` now takes
  what can put an edit back — a `Domain` for an editor, the `Score` itself for a
  page — and keeps it beside the identity, which is the scope the pile has.
  `distribute` asks those and nothing else; the views are told only to redraw,
  which is what a view is for. `Editor.project_legs` and `Score.project_legs`
  are gone: they were the view-shaped participant protocol, and one way of
  applying is the point.

  The refusal survives for the case it actually describes — an entry naming a
  structure nothing in the context can write to — and no longer blames a window.
  Both readings that lost are worth recording: **a stack per box** would drop the
  shared order the design asked for (a stroke inside a box and a drag of that box
  would stop having an order between them), and **skipping the unappliable entry**
  loses an edit from the order, which `Application.step` already refuses to do
  and rightly.

- ✅ **No client binds a MIDI channel** *(found 2026-09-29, closing `crates/clausters-server/PLAN.md` `T9`)*. `/midi_bind`, `/midi_unbind` and `/midi_map` say what a
  server's MIDI plays -- its live input and, since `T9`, a lane's MIDI
  messages -- and neither client has a builder for them: a script sends them
  raw with `send_msg` (`crates/clausters-server/examples/event_lane.py` does). The builders belong
  beside `lane_set` on the server, the same verbs in both clients
  (`clients/web/PLAN.md` follows this entry), with the docstrings saying what
  a binding reaches. `/midi_bindZone`, `/midi_query` and `/midi_ump` (MIDI 2.0
  packets in, `crates/clausters-apps/PLAN.md` `X3.11d4`) joined the set
  without builders either. **Fixed 2026-09-30**: `ServerMidi`, a mixin of
  `Server` beside `ServerTransport` -- `midi_bind`, `midi_bind_zone`,
  `midi_unbind`, `midi_map`, `midi_ump` sent and not awaited, as `Node.map`
  is, and `midi_query` answered as a `MidiBinding` per channel -- in both
  clients at once (`midiBind` ... `midiQuery`, a `Map` for the dict); the
  root examples that sent them raw use them.

- ✅ **Eight example pairs drifted while the audit could not say so**
  *(found 2026-09-30, fixing the pair audit)*. From 2026-09-19 to 2026-09-30
  the audit read an empty side of a parity row as a call, so 68 of 71 pairs
  differed and nobody read the list. With that fixed, eight differ for real,
  each to be read verb by verb and either ported or declared with a reason:
  `editors/edit_curve` (a `MonotonicTimebase` only Python makes),
  `editors/edit_env` (an `Env` built at different places), `editors/edit_multitrack`
  (an `events` call only Python makes), `editors/patch2` (an `entries` only the
  page reads), `panels/standalone` (three `join`s on the page),
  `transport/conductor` (a `queryInfo` and a `free` only Python has, a
  `refresh` only the page), `transport/sync` (a `refresh` on the page) and
  `views/layers` (an `onClosed` on the page). **Fixed 2026-09-30**: four were
  ported (`edit_env` builds its envelope after the session, `edit_multitrack`'s
  page writes the session into its origin private file system as the script
  writes it to disk, and `load_multitrack` gained the page that reopens it;
  `layers` ends on `wait`), one lost a dead line (`conductor`'s unused
  `query_info`), three are the platform's and declared (`edit_curve`'s
  wall-clock timebase, the `refresh` a page awaits where a Python setter
  reads), and three were the audit's own: a JavaScript `import { A as B }`
  and a call on a dict's element were misread, and names imported from
  node's modules were taken for the client's.

- ✅ **An editor that plays draws no cursor unless the script opened the
  session's host first** *(found 2026-10-05, the first look at
  `notation/score_editor`; done 2026-10-07)*. `edit` resolves its host as `plot` does
  (`Application.resolve` -> `plot._ambient_host()` with no server), so with
  no `session.gui()` before it the window opens on a host that stands alone:
  it is a client of no server, reads no transport position, and the play
  cursor is never drawn -- while the sound plays, since the editor resolves
  its *server* on its own. Every editor that plays has the dependency (the
  multitrack, the audio editor, the roll, the score); the first three never
  showed it because each of their examples calls `session.gui()` on the line
  before `edit`, and the score's did not. **Decided 2026-10-05: an editor
  does what `scope` does** -- it hands `_ambient_host` the server it plays
  on, so the owned host boots with that server's address and shared-memory
  segment. To settle while doing it: `_ambient_host(server)` reboots an owned
  host that was booted without the leg, which closes the windows open on it
  (a `plot` opened before the editor); and the editors that do not play (a
  curve) keep asking for no server. The web client's twin is `plot.ts`'s
  owned host, and it changes in the same commit.
  *(Done: an editor answers the server it plays on (`Editor._plays_on`,
  `playsOn`), `Application.resolve` hands it to the ambient resolution, and
  the four editors that play answer theirs — the roll and the score `None`
  where there is no server to play on. What was to settle: the reboot stays
  `scope`'s rule and is said in the editor's docstring — a `plot` open on a
  host booted with no server closes when an editor that plays is opened after
  it. In a page the owned host was already a client of the page's engine, so
  the cursor was missing only for a server holding an engine of its own;
  `resolveHost` takes the server, as `scope` now hands it too, and keeps one
  host an engine rather than closing anything. A `Server` built over a page
  connection — every `Session.embed` — named no engine, so that branch never
  ran until the connection named its own (`PageConnection.engine`); the
  suite's `scope.html` now asserts which host its windows are on. A server over a socket named
  no engine a page's host could be wired to and got the page's host; that
  was closed the same day: `clients/web/PLAN.md`, Found by use, "A page's own
  host is never a client of a server over a socket".)*

## Found by use: the entries that were fixed

- ✅ **A stale declaration in an optional block reads as a missing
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
  *(Fixed 2026-11-29: `test_native_parity.py` reads each optional block out
  of the binding's source -- a `try:` whose `except AttributeError:`
  returns before its `_HAS_*` flag is set -- and holds every name it
  declares to an export of the crate gated by that block's feature,
  `notation` or `verovio`. A name the crate no longer exports, or one
  under another feature, fails it with the name and the block.)*


- ✅ **A notebook example that writes files cannot run cell by cell in an
  interactive session** *(found 2026-10-14, fixed 2026-10-15)*. Every example
  resolves its output directory from `__file__`, and `clausters-editor`'s
  session defined none, so the first cell of every notebook that writes a file
  or passes a `data_dir` failed with a `NameError`. Decided once, in the
  runner: the session sets `__file__` to the saved document it runs, as a
  file run by Python and the usual cell runners do, and the examples keep
  their one rule (the `examples` skill says so).

- ✅ **The root lacked `Node`, already exported by the web client.** The base resource handle now imports from `clausters` as well as `clausters.defs`, matching both clients while adding persistent plugin event verbs.

- ✅ **An edit to a voice's legato or slur does not rewrite the other**
  *(found 2026-10-10, closing `C73e`)*. A rendered `pvoice` writes both
  shapes of its articulation -- each note's `legato`, and the `tie` keys and
  slur spanners derived from it -- as the user asked. They agree when they are
  written; after that nothing keeps them so: a notes editor changing a
  `legato` leaves the slur, and a score editor drawing a slur leaves the
  `legato`. The rule that derives one from the other exists
  (`clausters_core::event::notation::articulation`), but the document no
  longer has the joins it ran on -- the render's links between notes are not
  stored -- so a rewrite needs the line a note belongs to (its `voice` and
  `staff`, which the score editor separates by) and a decision on which shape
  wins when both changed.
  *(2026-11-08: the joins are stored since `J11` (`joins` on each joined note,
  read by the playback). The user settled that a pattern's render writes
  MIDI data, so it stops writing the ties and slurs, and that a tie is the
  page's and never an event's shape; what is left is keeping the joins and
  the slurs in agreement. The work is `crates/clausters-document/PLAN.md`,
  `O36`; this entry closes with it.)* *Fixed 2026-11-08 by `O36`: a
  pattern's render writes its joins alone, and a join edited and a slur
  edited each derive the other.*

- ✅ **The API reference leaves out 26 public-named modules, and nothing says
  which of them are meant to be out** *(found 2026-09-21, splitting the
  reference into one page per package; fixed the same day)*. The module list in
  `docs/gen_api.py` (before that, in `pydoc-markdown.yml`) is written by hand,
  and every module added after it was written is missing from the published
  reference with no error: `clausters.config`, `.launch`, `.log`, `.segments`;
  in `base`, `appclock`, `bulk`, `destination`, `environment`, `ids`, `loop`,
  `moment`, `rand`, `time`; in `defs`, `info`, `patch`, `pv_expr`; in `gui`,
  `handle`, `ids`; and eight of `gui.editing` (`application`, `edit`, `events`,
  `multitrack`, `playback`, `points`, `samples`, `trace`). Some are internal
  and meant to stay out (the id allocators, probably), some are plainly
  public (`segments` is what a cut yields). The same hand-written-list defect
  shipped a wheel without `clausters.gui.editing` the same day; the packaging
  side was fixed by discovery.
  **The decision:** which of these are public. Then the list is completed, and
  the unpublished ones are named in `gen_api.py` with the reason, so that the
  script can **fail on any public-named module that is in neither list** --
  which is what keeps the next one from going missing the same way.

  All 26 were public: each has a module docstring written for a reader, and
  the package marks private with a leading underscore and nothing else. So
  there is no list at all now -- `gen_api.py` walks the package and publishes
  every module whose dotted name has no `_` component, one page per module,
  and fails when `SUMMARY.md` does not name exactly those pages (mdBook renders
  nothing it does not name). The same pass found the filter publishing private
  classes whole and every dunder: pydoc-markdown's `exclude_private` is checked
  after "has members -> keep"; an expression replaces it.

- ✅ **`edit(curve)` could not be told the value range, so an amplitude
  envelope's zero was unreachable by hand** *(found 2026-09-21 by the user, by
  ear, drawing in `editors/edit_env`: "I am setting the curve to zero at the
  start but it still sounds", then "it never reaches zero, not at the end
  either"; fixed the same day)*. A view with no declared axis derives one --
  `envshape::curve_range`, the break-points' own range with a tenth of headroom
  -- so a curve over `0..1` was drawn against **-0.1 .. 1.1**: the floor of the
  field was -0.1 and zero sat 8.3% up it. Dragging to the floor gives a small
  *negative* amplitude, which does not silence anything, it inverts the phase.
  The envelope was never wrong -- `Env.set_points` on a drawn zero gives
  `levels [0.0, 0.0, 1.0, 0.0]` -- the field was.

  The headroom is right where it was written: a range that is not known needs
  air, and a flat curve needs a band to be dragged in at all. What was missing
  is a way for a caller who *knows* the range to say it, and the example that
  found this had one before `edit` existed -- the hand-built window passed
  `bpf(min=0.0, max=1.0)` straight to the widget, so its floor was a real zero.
  Driving the same widget through `edit()` lost it.

  `PointsEditor` takes `min`/`max` now, both or neither, and they reach it
  through `edit(curve, min=, max=)`. It is the axis's **floor, not a clamp**:
  `envshape::curve_axis` already widens a kept axis and never narrows it, so a
  point dragged outside still grows the field. Both examples declare `[0, 1]`.

- ✅ **`Editor.window` handed back a handle in one client and a bare number in
  the other, so a widget the caller passed in was reachable from a script and
  not from a page** *(found 2026-09-20, rewriting `editors/bpf` as `edit_env`
  over the two clients; fixed the same day)*. An editor takes `extra` -- widgets
  appended after the picture, the caller's own, which the editor never touches --
  and the only way to bind one is to resolve it **by name** on the open window.
  Python's `Editor.window` returns what `open()` returned, a
  `clausters.gui.handle.WindowHandle`, which subclasses `int` and resolves
  names; the TypeScript getter returned `this.windowId` while the handle sat
  beside it in a private `windowHandle`, so `editor.window.widget("play")` did
  not exist on that side.

  **What it cost was almost the example.** Writing the page against what it
  could reach meant dropping the curve menu and the play button, and then
  dropping them from the script too so the two would match -- an example cut
  down to the smaller client, with the shortfall filed as a divergence to live
  with. That is the wrong reading of the rule: an example never *invents*
  surface, but a surface one client has and the other does not is a defect to
  fix, and going the other way is how a gap becomes permanent. The getter now
  returns the handle in both, `id` returns the number in both, and both examples
  have the menu and the button.

- ✅ **`seq.Automation` is three things fused, and one of them is a second
  implementation of what the crate already plays** *(found 2026-09-20 by the
  user, asking for the module to go into quarantine beside `form`, which is
  where it came from: "it was a mistake to keep the Automation class, because it
  clashes with the multitrack editor's new Automation class"; fixed the same
  day)*. The class carries three unrelated responsibilities, and only the third
  is its own:

  1. **The curve** — `self.env`, an `Env`. Built with `points_to_env`, read with
     `env_to_points`, measured with `sum(env.times)`. Borrowed whole.
  2. **The binding** — `targets`, `name`: which `(node, control)` the curve
     drives. The same thing `multitrack.Automation.target` says, and says
     better, because the document's version names a port rather than a live
     node id.
  3. **The server resources** — `buf`, `bus`, `node`, `frames`, `LANE_DEF`,
     `auto_lane_def`, and `prepare`/`refill`/`play`/`stop`/`free`. A renderer of
     control curves, not a structure.

  **The name is the visible half of it.** `clausters.multitrack.Automation` is
  the document's curve over one parameter, and it is the one that deserves the
  word; two classes called `Automation` in one package, one of them frozen, is
  the collision the quarantine exposed rather than caused.

  **The third responsibility is the real finding: it is written twice.** The
  same job — a curve drives a control over time — exists as
  `clausters_core::mixer::curve_def` plus
  `clausters_document::multitrack::nodes::curves`, in Rust, once, and the
  multitrack's curves are heard through it today (`examples/editors/edit_multitrack.py`,
  "the curves are heard"). The maths agrees — both sides evaluate segments with
  `clausters_core::envshape` — but the mechanics do not, and the crate's is
  better at three things the client's cannot do at all:

  - **A locate costs no message.** The crate's lane synth takes `at` and `step`
    and reads its table against the transport's own position; `Automation` derives
    a playback rate from `dur` and runs from wherever `play` started it.
  - **The curve owns its port.** `instance::hand_ports` withholds from the hand
    every port a curve drives, so a fader under a curve does nothing and a
    reconcile does not silence the curve — the bug that entry records (adding a
    box to a track stopped its automation from being heard). `Automation` maps
    with a bare `/node_map` and nothing arbitrates.
  - **It survives the node being remade.** `CurveState` re-maps when the owner's
    generation changes; a clip dragged to another track keeps its curve.

  And the client's half is written **twice over** — `seq/automation.py` and
  `seq/automation.ts`, each defining its own `clausters.auto_lane` — which is
  the shape the non-divergence rule exists to prevent.

  **The fix, decided with the user and shipped the same day.** Three moves:

  - **`Bpf`**: an envelope in **absolute coordinates**, beside `Env` in
    `defs/ugens`. The same composite datum in another basis — `Env` measures
    segment durations from `levels`/`times`/`curves`, a `Bpf` is a list of
    `(at, value, shape, curve)` — and nothing else: no buffer, no bus, no
    `prepare`. It is a *specification*, which is why the renderer does not
    belong in it. The conversion is already written and already outside the
    quarantine (`env_to_points`/`points_to_env`), and the two are to be
    **interchangeable**: everything that takes an `Env` — `env_gen`, `plot`,
    `Buffer.gen("env")`, the editor — takes a `Bpf`, and the reverse.
  - **`seq.Automation` is removed**, not moved. There is no renderer to
    preserve: the one that is used is in Rust, and the capability it wrapped is
    not lost — `Env` + `EnvGen` drives a control live today, and the
    multitrack's curves are played by the crate.
  - **`PointsEditor` stops being typed on it.** It was born editing an `Env`
    (`G21`'s `bpf` widget and `examples/editors/bpf.py`, "draws an envelope and
    hears an `EnvGen` play it"); `C23` hung `Automation` on it afterwards
    ("reusing the bpf editor (G21) for the curve"), and the `isinstance` in
    `is_curve` is the residue of that order rather than its reason. It edits a
    curve: an `Env`, a `Bpf`, or a `multitrack.Automation`, whose `points` are
    already that shape.

  **What this deliberately does not build.** A client class that renders a
  control curve into a table for a `PlayBuf` to read — over an `Env` or over a
  `Bpf` indifferently — is a reasonable thing to want and is *not* part of the
  specification. It is written down here and built later, if something needs it.

  **The pass, package by package** (the surface is one, so it closed in one
  commit): `defs/ugens` gained `Bpf` and `env_gen_args` in both clients; `play`
  and `plot` lost the `Automation` branch (`plot` already rendered an `Env`);
  `gui/editing/points` lost the import and the `isinstance`; `seq/__init__` and
  `seq/index.ts` lost the re-export; `examples/transport/automation_lane` and the
  sweep cell of `examples/basics/verbs` went in both clients, and
  `examples/editors/edit_curve` is written over a `Bpf`; `timelines.md`'s
  "Automation: a curve as a timeline item", `routines-and-clocks.md`'s
  "Automation: a curve driving a control" and the `Automation` rows of
  `verbs.md`/`composition.md` went with them, in both books, as did
  `docs/architecture.md`'s row and the two `example-parity.md` sections;
  `test_automation.py` became `test_bpf.py`, and the seq and form vectors were
  regenerated.

  **Two things the pass turned up that were not in the plan.** The crate-points
  conversion existed **twice** — `gui/editing/points` had the pair that
  `multitrack.Automation` needed, so it moved to `clausters.multitrack` as
  `crate_points`/`flat_points` and both call it. And `form`'s `Element` could
  only ever wrap a curve **because that curve played itself**
  (`form/render.py`, `hasattr(wrapped, "play")`); a `Bpf` is data and plays
  nothing, so the `a_curve_on_its_event` parity vector could no longer be
  built and was dropped rather than given a substitute body — `form` is frozen
  and a vector kept alive by scaffolding is worse than one fewer case.

  **What the name question settled.** A `Bpf` has **no `name`**. The one
  `Automation` carried defaulted to its first target's control
  (`self.targets[0][1]`) and reached only two screen labels, both of which the
  caller already supplies — `edit(title=)` and `plot(label=)`. A
  `multitrack.Automation` keeps its own, because there it is the lane's name and
  the session saves it.

- ✅ **`clausters-gui` was documented as a command and declared as none**
  *(found 2026-09-19, reported from another project following the README's
  install check; fixed the same day)*. `pyproject.toml` declared one console
  script, `clausters`, while the README's verification step, the server book's
  `docs/cli.md` and the client book's `getting-started.md` all said the wheel
  puts *both* binaries on `PATH`. `_cli.py` already had `gui_path()` — same
  precedence as `server_path()`, and its error worded as a command — so only
  the entry point was missing: `gui_main()` execs it and
  `clausters-gui = "clausters._cli:gui_main"` declares it. An installed package
  can now start the visual server by name, not only through `Session.gui()`.

- ✅ **Two group verbs exist on the wire and in neither client: `/group_parallel`
  and `/group_sortMode`** *(found 2026-09-15 while writing the `/server_load`
  example, which wanted a parallel group so the `dsp` rows would move and had
  nowhere to ask for one; closed 2026-09-16 when the user asked for both verbs
  in both clients)*. Auto-ordered groups and parallel groups are two of the
  server's own additions over scsynth, `docs/schemas.md` documented both, and a
  client could only reach them by spelling the message -- which is what
  `clients/python/tests/test_session.py` did
  (`server.send_msg("/group_parallel", band.id, 1)`), and a raw `send_msg` in a
  *client* test is the tell.

  **What shipped.** `Group.auto_order(mode=True)` and `Group.parallel(mode=True)`
  in Python, `autoOrder`/`parallel` in TypeScript, each answering the group so it
  chains onto the constructor (`Group().parallel()`), each taking `False` to hand
  the mode back. The pair of examples is `basics/group_order.py` /
  `basics/group-order.html`: four voices on four private buses under one mixer,
  added **backwards** so the mixer reads buses nobody has written yet, and one
  `auto_order()` that makes the chord sound -- the two files print the same tree,
  node id for node id. Both books say a group also decides *how* its members
  run, and `docs/auto-order.md` and `docs/parallel.md` now name the client verb
  beside the command.

  **What writing the example taught, and it is in the example**: the analysis
  reads a bus index that is a constant **or a control**, so a mixer whose inputs
  are `in_(first + n)` is a barrier the server cannot place -- one control per
  bus is what makes an auto-ordered def work. The first draft had exactly that
  bug and printed an unchanged tree.

- ✅ **The manual ordering family is in neither client either: `/node_before`,
  `/node_after`, `/node_order`, `/group_head`, `/group_tail`** *(found
  2026-09-16 while documenting `auto_order`, whose docstring wanted to name the
  verbs it disables and found there were none -- a dangling `{@link}` in the
  TypeScript one is what said so out loud)*. The docstrings name the wire
  commands instead, which is honest and is not the fix: this is the same class
  of gap the two group verbs were, five commands wide, and it is the older half
  of the subject — `AddAction` places a node **when it is made**, and nothing in
  either client moves one afterwards. The shape follows `auto_order`: verbs on
  `Node` (`before`, `after`, `order`) and on `Group` (`head`, `tail`), each
  answering the node so they chain, in both clients in one commit. Worth taking
  with the fact that auto-ordered groups refuse them: a client that has both
  should say which one a group is under, which is a reading of
  `Server.query_tree` and not a new command.

  **What shipped (2026-09-18).** `Node.before(target)`, `Node.after(target)` and
  `Node.order(*nodes, action=AddAction.AFTER)`, `Group.head(*nodes)` and
  `Group.tail(*nodes)` in Python, the same five in TypeScript (`order` takes the
  list and an options object, the shape every other method of that client
  takes), each answering the node so a move is one expression. `order` is the
  one that earns the batch: the first node lands where `action` says and each
  one after it behind the previous, so a chain arrives as a chain rather than as
  a race between five commands. `AddAction.REPLACE` is refused in both clients
  before anything is sent -- it frees what it replaces, which is not a move --
  and a call with no nodes sends nothing rather than a malformed message.

  The pair of examples is the one the group verbs left: `basics/group_order.py`
  / `basics/group-order.html` now do the same graph **twice**, by hand
  (`mix.order(*voices, action=BEFORE)`, then `mix.before(voices[0])` to put it
  back wrong) and then by analysis, which is also what shows that the two do not
  mix. Both print the same four trees, node id for node id -- checked by running
  them, the page in a headless browser.

  **The other half did not come free.** "Which order a group is under is a
  reading of `Server.query_tree`" is wrong about today's wire:
  `/group_queryTree.reply` carries no sort mode, and `/group_dumpGraph` says
  `auto`/`manual` only inside its debug string, which is the one thing the books
  tell a client never to scrape. So it is a reply change, not a client verb, and
  it is written down in the `crates/clausters-server/PLAN.md` ("Found by use", "A group's sort mode
  is in no structured reply").

- ✅ **The multitrack example is a driver with an editor in it, and it should be
  `edit_multitrack.py`** *(the user, 2026-09-10: "the multitrack_audio.py
  example is no longer any good as it is. It had to be redone with edit and
  without all the manual callbacks it has ... it should be called
  `edit_multitrack.py` and be almost as simple as `edit_samples.py`")*.

  `examples/editors/multitrack_audio.py` opens the piece with `edit` already —
  what is wrong is everything around it. `sound_the_piece` is a hand-written
  driver: a node per region, a table from region id to node, one `/node_set` per
  edit, plus `track_gain`/`region_gain` sampling the curves in Python, a
  `on_locate` that cues the transport and a poll that redraws a counter. Beside
  `edit_samples.py` — a take, one `edit`, a `hear()` — it reads as a different
  kind of program, and it is: **the library has no verb for sounding a piece**,
  so the example writes one.

  So the rename is not the work; the verb is. What the simple version needs is
  something a client can say — `piece.play()`, a `Transport` that takes the
  editor, whatever it turns out to be — and that is the same subject as `G35.3 +
  G35.4` in the GUI plan (a clip's gain and a track's gain are two controls in
  one chain) and the **node system, specified** entry beside it (what a track's
  groups are, and that a curve's `gain` is the knob's `gain`). Until one of them
  exists, rewriting the example to be simple would mean deleting the only place
  a piece can be *heard*, which is the one thing that makes it a test surface.

  The target shape, so it is not re-derived later: takes on the server, a
  `Multitrack` written out plainly, `session.gui()`, **one** `edit(piece, …,
  sources=…)`, and a `hear()`/transport the library provides. Rename to
  `edit_multitrack.py` when that lands, so the four editor examples read as one
  family (`edit_samples`, `edit_curve`, `edit_notes`, `edit_multitrack`).

  **Done 2026-09-10, and the verb went where the user said it belonged**
  *("The application **is** the editor used with the edit verb, it is not something to build in a separate example")*. The driver is now the editor's
  own half — `gui.editing.playback` in both clients: the reader def, one resident
  node per box in a group the server's transport governs, the mixer's rules over
  a track's mute/solo/level, and the transport with its row of three widgets,
  which is the **view's** and not a script's `extra`. `edit(piece, …,
  server=…)` is what turns it on, `MultitrackEditor.play`/`pause`/`stop`/`locate`
  are the verbs, and `data_changed` keeps the readers in step with whoever
  edited. The example is what was left over: four takes, a piece written plainly,
  `session.gui()` and one `edit` — beside `edit_samples.py` at last, with
  `edit-multitrack.html` its twin.

  **Two things it does not do, deliberately.** A curve is drawn and not heard
  (the chain, `G35.3 + G35.4`, and the node system beside it), and a piece opened
  with no server still edits — which is what makes "the editor is the
  application" true rather than "the editor needs a server".

  It also closed a gap nothing had reported: `Editor.locate` did not exist while
  `_observe` already called `composed_in.locate(...)`, so a ruler clicked inside
  an entered box would have raised `AttributeError` the moment anything set
  `composed_in` — which nothing did. Both are there now: the hook, and the piece
  setting itself as what an entered window is composed inside.

- ✅ **`form.Element` is a word two layers spend on different things, and one
  of them is frozen** *(found 2026-09-08 by the user, reading the multitrack
  widget: "Element is a term used in form"; renamed 2026-10-07)*. `clausters.form.Element`
  is a thin adornment over an event, a timeline, a buffer or a pattern — an
  onset and a duration, and nothing else. The GUI host's `Element` is the leaf
  of a widget tree, one object implementing one trait (`crates/clausters-gui`'s K track,
  and the directory `host/elements/` every widget lives in). They are two
  layers and they never meet in one file, which is why nothing has broken; what
  they cost is a reader's double take on every line either appears in, and the
  project's own rule says a word this domain owns never names a second thing.

  **The frozen one moves**, because that is the one with nothing built on it:
  `Element` -> `FormElement`, with its file (`clausters/form/element.py`,
  `clients/web/src/form/element.ts`) — 30 mentions in Python, 55 in TypeScript,
  plus the handful outside the module (`render.py`'s dispatch and its
  docstrings). The host's keeps the name it has had since the widget API
  became one.

  It is a rename with no behaviour in it, so it lands whole or not at all, in
  **one commit across both clients**, with `form.md` and the `render` docstrings
  read again afterwards rather than swept: an uncountable word swapped for a
  compound leaves sentences that parse and no longer mean anything, which is
  the rule `CLAUDE.md` states as *a rename is not a search-and-replace*.

  *(Renamed: the class is `FormElement` and its file `form/formelement.py`,
  `form/formelement.ts`, in both clients at once; the five primitives and
  `Aggregate` keep their names. Read again afterwards: the article before the
  name, and "an arrangement `Element`" in `play`, `render` and the verbs page,
  which is "a `FormElement`" now that the name says whose it is.)*

- ✅ **The tempo map was written out under two names** *(found and fixed
  2026-09-05)*. `TempoMap.dumps` / `loads` here, `dump` / `load` in the C ABI,
  the wasm export and the web client — found by the pair audit, which saw the
  two examples calling names that did not pair. Renamed to `dump` / `load` on
  both `TempoMap` and `TempoClock`, since the `s` of `json.dumps` marks a
  string variant against a file one and there is no file variant here.
  Breaking, and pre-1.0, so no alias: `docs/decisions.md` carries the rule it
  settles.

- ✅ **An automation's lane is freed on a beat length computed from one tempo**
  *(found 2026-09-05, reading the fundamental structures after the tempo-map
  ownership question was raised)*. `Automation.play` schedules the curve's
  `/node_free` with `delay_beats=dur_beats`, and computes that length as
  `dur_beats = dur_secs * clock.tempo` -- the tempo the clock reads **now**,
  multiplied by a wall-clock duration. Across a tempo change during the curve
  the two disagree: the free lands early under an accelerando and late under a
  ritardando, so the lane synth is cut off the curve's tail or left running
  past it.

  An `Automation` is a curve whose length is a wall-clock fact
  (`duration_unit = "seconds"`) and whose synth sweeps on wall clock -- the
  `/synth_new` already carries `dur_secs`, correctly. Only the *scheduling* of
  the free crosses into beats, which is the clock's own arithmetic and not the
  curve's: `TempoClock.beats2secs`/`secs2beats` both go through the map, so the
  truthful span is
  `clock.secs2beats(clock.beats2secs(at) + dur_secs) - at` -- a length in beats
  is never a duration times a tempo, it comes from two positions. That is the
  same rule `form.element.end_beat` states one layer up, and the same one the
  take-length fix above landed for a `Vector`.

  Small and blocked by nothing; it lands in both clients, since it is one
  conversion in two languages. It is **not** the ownership question below --
  that one asks where a map should live, this one uses the map that is already
  there.

  **Fixed 2026-09-17**, in both clients: the free is scheduled
  `secs2beats(secs(at) + dur_secs) - at` beats after the routine's logical beat,
  and a test on each side starts a two-second curve at beat 0 against a tempo
  doubling at beat 1 and finds the free three beats later, where the scalar
  said two.

- ✅ **Nothing fundamental holds the tempo map, so every structure that needs it
  reaches for a scalar** *(found 2026-09-05 by the user, reading the tempo-map
  prop that had just been wired through to the host: "the editor holding the
  tempo is a problem. The editor represents editing actions on the contents, not
  the contents" -- and, on the first draft of this entry, "Form is a secondary
  module built on the fundamental structures: TempoClock, Timeline, Env,
  Automation")*.

  `Editor.tempo_map` is where a piece's tempo actually lives today: the
  constructor takes one or builds `TempoMap(tempo)`, `Editor.tempo` is a reading
  of it rather than a field, every beats/units conversion the view makes goes
  through it, and the `tempo_map` axis prop the host now draws its beat ruler
  from is the **editor's**. A view holding content is the wrong shape -- an
  editor is the acts a hand performs on a piece, and a tempo map is as much the
  composition as an onset is.

  **But the editor is a symptom, not the site.** The fix is not to move the
  field into the arrangement: `clausters.form` is a secondary module built *on*
  the fundamental structures, so a map living in an `Aggregate` would put the
  answer one layer above the structures that need it. The question is what a
  **fundamental** structure asks when it has to cross beats and seconds, and
  today each one answers differently:

  - `seq.Automation`, which manages no time at all, converts one inline with a
    scalar -- `dur_secs * clock.tempo` -- and gets it wrong. **That is a
    separate bug and has its own entry below**; it belongs here only as
    evidence, because a structure with no business converting time did so
    anyway, and the reason it reached for a scalar is that there was nothing
    else in reach.
  - `seq.Timeline` is a `(beat, item)` sequence with no tempo at all, and
    `follow_transport` takes `tempo_map=` as an argument -- correct, and it
    shows that the caller is expected to carry the map to the structure.
  - `form.element.tempo_map_of` invents a constant map wherever none was
    handed in, at every call site that converts (`to_event`, `to_events`,
    `end_beat`).
  - `crates/clausters-document` refuses it on purpose and says so: `SecsToBeats`
    is a converter the caller supplies, because "the conversion needs the
    piece's tempo map and a position, and the document transports references
    without interpreting them".

  So the map is a fundamental structure in its own right -- `TempoMap` is a pure
  function of a beat, meaningful for a piece nobody is playing -- and the two
  things that *keep* one are a view (`Editor`) and a running clock
  (`TempoClock`). The removed `FormEditor._adopt_map` was the visible cost (the
  entry outlives it: the tempo map still has no owner among the fundamental
  structures, and the session in `clausters-document` is where `O21` gives it
  one): the clock's map
  wins over the editor's on `play` and on `render`, with a redraw where they
  differ, and that reconciliation exists only because two non-owners each hold a
  copy.

  Three answers, and the choice is a decision:

  1. **The clock owns it and everything reaches it.** `clock.map` is already the
     real one; the work is removing every scalar path (`Automation.play` asks the
     map at a position, `Editor` reads rather than keeps). Cheapest, and it
     leaves a piece nobody is playing with nowhere to put its tempo -- which the
     map's own docstring says is a case worth supporting.
  2. **`Timeline` owns it.** The closest fundamental structure to "the piece":
     it holds `(beat, item)` and is the thing a `Playhead` plays, so a map on it
     makes it the beat-to-second authority for what it holds, with no clock
     needed to ask. It also means a piece can be analyzed, drawn and rendered
     before anything runs.
  3. **The session owns it**, one map per piece, read by the clock and by every
     view without either owning it.

  Whichever it is lands in both clients, and the host needs no change: it takes
  the map as an axis prop and does not care who sent it.

  **Re-read 2026-09-16: ownership is the second question, not the first.** An
  audit of every use of `TempoClock` and `TempoMap` (after two live-coding bugs
  in one session: `clock.tempo = x` re-sloping the map, and wall-clock
  timetags jittering by a block) found that the code treats **two beat axes as
  one** -- the beat of the **content** (where an item sits) and the **clock's** beat
  (how far a run has gone, accumulated across passes, `quant`s and restarts) --
  and **two kinds of tempo as one**: the content's, authored and read by views,
  passes and bounces, and the performance's, a live gesture that belongs to a
  run. Live coding with a bare clock is the one case where the pairs coincide,
  which is why that case works and the others do not. So the work opens with a
  **conceptual classification and unification** -- the axes, the two tempi,
  what each structure holds and in which unit, and the use cases each serves --
  and ownership is decided inside it. The defects the audit found, each one
  evidence for that classification:

  - `Playhead` converts position by clock-beat differences, so a tempo change
    sounds shifted by whatever clock beat the pass started on (verified: a
    change at timeline beat 4 sounds at timeline beat 2 for a pass started at
    clock beat 2).
  - `Transport` and `Editor` copy the map they are handed, so a later
    `set_tempo` on the clock never reaches the line or the ruler (verified:
    beat 16 at 6.0 s on the clock, 8.0 s on the transport).
  - `Transport.anchor` places the line's origin through the map from the
    content's beat 0 while the sound is scheduled on clock beats.
  - In the multitrack editor, `Editor.tempo_map` and
    `Playback.transport.tempo_map` go stale when `Bridge.refresh` rebuilds the
    map after a tempo edit (read in the code, not run).
  - `TempoClock.map` is indexed in clock beats but documented, handed to views
    and saved by `dump` as the content's map.
  - `Editor.tempo` and `Transport.tempo` read the starting tempo and replace
    the map when assigned, while `TempoClock.tempo` is the sounding tempo and
    read-only.
  - `TempoClock.tempo` read inside a routine answers for the physical beat, not
    the routine's logical one.
  - `Automation.play` converts its length with the scalar `clock.tempo`, so
    inside a ramp a 2 s curve is scheduled for 1.49 s (verified; its own entry
    is below).
  - `join_transport` replaces the clock's map with one segment and drops any
    content map it held.
  - `render(tempo=)` and `Session.nrt(tempo=)` take only a scalar, so a timeline
    cannot be bounced with its map.
  - Two clocks sharing one map agree only if they started on the same beat.
  - `form.element` invents a constant map at every conversion that names none.
  - `Multitrack.tempo` is written in bpm and `TempoClock`/`TempoMap` in beats
    per second, with no common unit between the document and the clock.
  - In NRT each clock renders only itself (`clock.render()` walks its own
    queue), so two clocks of one script cannot render together.
  - In NRT a score's second *is* `beats2secs(beat)` of the clock that emitted
    it, so a clock started from a routine at second 4 still starts at second 0,
    and a `locate` or a loop has no physical now to rest on.
  - The web client ports all of the above one to one.

  **The frame, decided 2026-09-16/17 with the user.** Two kinds of time:
  **physical** (seconds, unalterable, always running) and **logical** (beats,
  whose unit's length is the tempo; metre and notation live here, and a
  performance converts it to physical). A logical time has an **access point**
  on the physical one, where it starts or changes. A `TempoClock` is a logical
  clock; a `TempoMap` is a **plan** of how a logical time varies along the
  physical one (or a record of how it did). The server knows no logical time.
  A multitrack is governed by physical time and uses logical time only to draw
  its rulers. The earlier "piece beat / clock beat" wording in this entry is
  superseded by this frame, and so is "piece" as the name of a structure: no
  structure is *the piece* -- a `Timeline` need not be one, a `Multitrack` is a
  document -- so this entry names the structure it means.

  **`Timeline` is a plan in logical time, and it plays itself.**

  - A `Timeline` organizes a `TempoClock` (holding the timeline's `TempoMap`)
    and a `Playhead`; both are **internal**. Its surface is adding items, its
    tempo map, and the verbs `play(at=)`, `locate`, `pause`, `stop`.
  - The clock is born on the timeline's zero, so a clock beat *is* a timeline
    beat and the contradiction `Playhead` has today (an external clock whose
    map is indexed from another zero) cannot arise.
  - The `Playhead` is the mechanism that gives the timeline random access
    (play from a beat, seek), not a public object.
  - A `Timeline` is playable, and **a timeline can contain timelines**: a parent
    simply plays its children when it reaches them, so siblings at different
    tempi start together by construction. A child remains an object that can be
    handled on its own.
  - A timeline is stateful, so **one instance has at most one parent**: `add`
    walks up the chain, refuses a timeline that already has a parent (naming
    `copy()`) and refuses an ancestor (no cycles) -- checked when the structure
    is built, at any depth, not while it sounds.
  - `copy()` gives a fresh clock and playhead stopped at 0, an independent map,
    children copied recursively, and stateless items (events) shared.
  - **A parent's logical length covers its children's.** A child that lasts
    longer than the parent's own items extends the parent, even with no items
    of its own there, so a parent can never be shorter than what it holds.
    Everything is planned, so this is computed when a child is added, and it
    takes **relative tempi**: each timeline is in its own units, so a child's
    length in its beats goes to seconds through its map and back to beats of
    the parent through the parent's map, from the beat it is placed at.

  **Following a server transport.** `Playhead.follow_transport` today listens
  to the transport's broadcasts and reacts after the fact: `play` becomes
  `playhead.play(at=position)`, `stop` a stop and a locate, with events stamped
  on the wall or device clock rather than on the transport's axis. The two
  things it joins are different in nature: the transport is **state in
  physical time** (frozen nodes, `TransportPos` readers, locate and loop exact
  in the engine), and a timeline is **a plan of discrete events in logical
  time** generated by the client ahead of `latency`. Joined that way they are
  two playheads that cancel each other, not a synchronization problem. Found
  on the way: after a locate, bundles already queued on the transport clock
  (which is monotonic) sound at the old position, and `/sched_clear` is the
  only clear there is, and it is global.

  - **The server knows only physical time.** Whether its logical grid leaves
    it -- the tempo of `/transport_set`, `/transport_locate` by beat,
    `/transport_play <beat>` and the position in beats -- is decision 6.
  - **Decided: a `Timeline` does not drive physical time.** The transport and a
    timeline are two different things.
  - **How the multitrack avoids the problem today.** It has one playhead, the
    server's. `MultitrackPlayback` (`clausters-editing`) converts regions from beats
    to frames once, through the document's map, and makes each a buffer reader
    following `TransportPos` under the governed group; an edit re-plans and
    diffs; play, pause, stop and locate are transport commands in samples, and
    nothing is ever re-cued. It plays no events: a region whose content is
    notes or a document node is skipped by the plan. The only place events and
    the transport meet is `Transport(head_clock="piece")` calling a client
    `source` on play and locate -- the two cancelling playheads again.
  - **Re-cueing from the client was examined and is costly.** It needs a
    scoped clear in the protocol, releases for notes whose note-offs are
    cleared (or they hang), locate and clear sent atomically, a locate itself
    stamped `latency` ahead so regenerated events are not late, and content
    that can be re-generated from a position (a plan, not a live routine).

  **A score player in the server (decision 5).** Compiling a timeline to a score
  the server plays by following the transport was proposed and dropped: **no
  new server structure is created to play a score.** The direction is the
  opposite one -- a score converts to a timeline of events, which is the
  simplest and shares the timeline's logic -- and a timeline following a
  transport does so from the client.

  **Both ways of playing a timeline are valid, and coexist** (how a timeline
  goes on a transport is decision 7).
  `tl.play()` plays it on the client's clock -- any destination (a server,
  MIDI, another OSC application), live edits and `set_tempo` heard at once,
  each timeline independent, which is what live coding needs -- and
  `tl.follow(transport)` plays it as a score the server follows. The server's
  single transport stops being a limit: following it *means* the timeline follows
  the shared physical time, and independent timelines go through the client.
  Four conditions keep the two from contradicting each other:

  1. **One mode per root, and the same verbs in both.** The root timeline
     plays on its own clock or on a server's transport, chosen by a property of
     the timeline, never both. On a transport, `tl.play`/`pause`/`locate` work
     exactly as the multitrack's playback does: they are the transport's
     commands, and the timeline follows the position internally. No clock or
     playhead is ever handled by the caller for a timeline. A transport is
     driven by one owner at a time -- an editor or a multitrack playback, or a
     timeline -- so the two playheads do not come back.
  2. **One implementation of the semantics.** Nesting, extent, loop, locate
     and the note-chase rule live in one place, driven by the timeline's own
     clock in one mode and by the transport's position in the other. Written
     twice, they would sound different.
  3. *(Superseded with the score player: condition 3 restricted what could go
     into a server score.)*
  4. **Following a transport is re-cueing from the client**, with the costs
     recorded above; the API looks the same in both modes.

  **Decided: a view holds no tempo, no clock and no tempo map.** A view only
  represents the structure it shows and edits; a conversion it needs is asked
  of that structure (a `Timeline`, the document), never kept. `Editor` and
  `Transport` lose `tempo=`, `tempo_map=` and their `tempo` property. The host
  still receives the map as an axis prop -- a value in a message -- re-sent
  when the structure's `map.version` moves, checked where views already
  refresh.

  **The fixed principle: an editor represents and edits a structure's data,
  and holds none of it.** For a `Timeline` the data is the notes -- beats,
  durations, every other parameter -- **and the tempo**: the tempo map is
  editable data living in the `Timeline` being shown. A ruler in beats is
  right for a timeline because the structure is in beats, but a ruler only
  draws the data and never contains it. The detail is settled when the
  timeline editor with its tempo map is built; the principle is not open.

  **Why views held one.** Not by design: a view draws on a physical axis
  (samples, milliseconds) content placed in beats, so it needed a conversion.
  The multitrack driver (July) and `Transport` (`691c9f68`, July, anchoring
  the line on engine samples) took a scalar `tempo` for it; `f939e589`
  (2026-08-31) made the scalar a `TempoMap` because it drew wrong across a
  tempo change, but kept it in the view as a copy, since no structure held a
  map. What stood for the composition then was `clausters.form`'s
  `Aggregate` drawn by `FormEditor`, which had no tempo, and `Timeline` was only the `(beat, item)`
  sequence a `Playhead` scanned. `form` was frozen, `FormEditor` removed and
  `Transport` moved to the server's position (`6988cb9d`), and the map stayed
  where it had landed: the conversion a view needed was taken for ownership of
  the data.

  **Decided 2026-09-17: one physical time, the same in RT and NRT.** As in
  sc3, a script has **one source of physical time** and every clock derives
  from it. In RT it is the system clock (or the sample clock under `lock_to`).
  In NRT **the system clock is logical** -- a clock at tempo 1 advanced by
  **one main routine** that wakes whatever is due next across **all** clocks,
  in seconds -- so what a script sets up when it runs happens at time zero,
  and what a routine starts at second 4 starts at second 4. Each `TempoClock`
  has its origin on that time in both modes, so `start`, `stop`, `freeze` and
  `locate` are one operation on the origin, and a script runs identically in RT
  and in NRT. No per-clock offset or accumulator: that was a patch for the
  per-clock render. It is the ground Phase 2 stands on, so it is built first.

  **Decided 2026-09-17: `TempoClock.locate(beat)`**, the addition decision 4
  names. It moves the logical beat without moving physical time: after it,
  `beat` falls on the physical now. Valid on a bare clock, as SuperCollider's
  `TempoClock.beats_` is, and its consequences are the semantics, documented
  rather than prevented:

  - Stopped: the held beat moves; the next `start` resumes there.
  - Queued routines keep their absolute beats: a locate forward wakes every one
    due before `beat` at once, late; a locate back makes each wait the
    difference.
  - Bundles already sent inside `latency` sound where they were; nothing
    recalls them (`/sched_clear` is global).
  - The map does not change: a locate back before a tempo change recorded live
    replays it as a plan, and a locate forward enters the tempo section there.
  - `quant` on the clock's own grid follows the new beat; a joined grid is the
    server's and does not.
  - Timetags and a `lock_to` clock follow, since the origins move.
  - A frozen clock stays frozen at `beat`; inside a routine on the clock, the
    routine's logical beat jumps and its next `yield` counts from there; other
    clocks, even sharing the map, are untouched.
  - In NRT it is the same operation, on the logical system clock.

  **Decided 2026-09-17: one engine per tree.** Nesting, extent, loop, locate and
  the entry rule live in one place (condition 2): the **root's** clock wakes
  the whole tree, and each child converts its positions child -> seconds ->
  root through the maps. One thread per tree, not per child; a child keeps its
  own clock and map, running it only when played on its own. The same engine
  is later driven by a transport's position instead of the clock (Phase 5).

  **Decided 2026-09-17: entering the middle of a child.** A child is a
  container, so a parent's locate or loop enters it at its corresponding beat,
  compared through physical time; inside, the rule already decided in "A pass
  re-cued from the playhead drops the clip the playhead is inside" holds --
  discrete contents start at the next onset, and an onset already passed is not
  recovered.

  **Decided 2026-09-17: a routine as an item.** It has no state to enter in the
  middle, so a locate past its onset does not recover it; a locate at or before
  its onset plays it when reached. Each pass plays a **fresh**
  `Routine(item.func)` rather than resetting the item, which may still be
  sounding from the last pass or on another clock, and the engine owns what it
  started: `stop`, `locate` and a loop's wrap unschedule the routines of the
  pass. A routine inside a child yields in the child's beats while the root's
  clock wakes it, so it runs on a view of the child's logical clock that
  translates `beats()` and `sched` -- the part of the phase to design with most
  care.

  **Phase 2 landed 2026-09-17, in both clients.** One physical time live and
  offline (`LogicalTimebase`, the offline drive over every started clock,
  scores stamped from each clock's origin), `TempoClock.locate`, and the
  `Timeline` as decided above: its own map, `play`/`pause`/`stop`/`locate`/
  `loop`/`position`, children in their own units on one engine per tree, one
  parent and `copy`, routines fresh per pass, items measuring in their
  timeline's beats. The two offline defects in the list above are fixed; the
  `Playhead` axis defect is gone for a timeline and stays for the `Playhead`
  itself, which is still public for what Phase 5 moves: `follow_transport`
  and the conductor examples, `gui.Transport`'s `source` (Phase 3), and
  `clients/web/examples/transport/sequencing.html`, which shares one clock
  between a pattern and a timeline under a live tempo slider -- moving it needs
  decision 2's answer for a timeline's tempo changed while it plays.
  `clausters.play(timeline)` and `render(timeline)` play the timeline itself;
  `render`'s `tempo` no longer applies to a timeline, which is decision 12's to
  review. `Timeline.from_pattern(tempo=)` gives the timeline that tempo. What
  "The mapping exists and is private to the `Editor`" (Future directions) left
  undecided about the public verb is answered by `Timeline.play`; its other two
  points stand.

  **Phase 3 landed 2026-09-17, in both clients.** `Editor` holds no tempo: its
  bridge asks the structure for its map on each use (`Editor.tempo_map`, a
  timeline's own map, the document's for the multitrack), a take's and a
  curve's editors have no beats ruler and keep their cursor and selection in
  seconds, and `edit()` lost `tempo`. `gui.Transport` is `PlayheadSync`
  (`notation.transport` is `notation.playhead_sync`): it holds no tempo either,
  and reads the map of the pass its `source` returns or of the `structure` it is
  given. The roll's catalogue view (`clausters-document`) takes the timeline's
  `tempo_map` as a fact and no longer requires a scalar. The host's axis props
  are unchanged and documented as the ruler's configuration. The two defects
  above about views copying and replacing a map are fixed.

  **Phase 5 landed 2026-09-17, in both clients.** `Timeline.transport` (and
  `transport_at`, in seconds of the transport's position) puts a timeline on a
  server's transport: the verbs are the transport's commands, the plan is
  stamped on the transport's clock through the timeline's own map, and a
  broadcast is where a conductor's locate arrives -- so following is the mode
  rather than a second mechanism. The server grew `/sched_clear "transport"`,
  the scoped clear the re-cue needs, and stopped reporting a cleared bundle as
  a rejected one. `Playhead` is **removed** from both clients: it had no users
  left, `clausters.form`'s render hands back the timeline it flattened to, and
  the conductor and sync examples are timelines on a transport.
  `clients/web/examples/transport/sequencing.html` moved too, and its slider
  now shows the two tempi side by side (decision 2's recipe: truncate the map
  at the position and write the tempo there). Decisions 2, 6 and 7 are decided
  below; several transports on one server stays a future direction in the `crates/clausters-server/PLAN.md`.

  **Phase 4 landed 2026-09-17, in both clients.** The multitrack is placed in
  seconds (decision 8) and every tempo is in beats per second (decision 11).
  `clausters-document` grew the `Second` axis and moved regions, fades, curve
  points, markers and the loop and punch spans onto it; the tempo and meter maps
  stay at beats as structures the document holds. Nothing that plans, draws or
  reads a multitrack takes a tempo any more -- the instance plan, the props, the
  intake, `MultitrackPlayback` (`locate`/`cue` in seconds,
  `secs_to_samples`), the multitrack editor's cursor and transport verbs, and the
  GUI host -- and `default_bpm` is gone from every door (core ABI 67).
  `DEFAULT_TEMPO` (one beat a second) is what a ruler reads where a multitrack
  states none. Session format **3**; `session::migrate` reads a format-2 file
  (bound as `session_migrate`/`sessionMigrate`, called by both clients'
  `Session.read`). `Multitrack.tempo_map()` / `tempoMap()` replaces the editing
  layer's `tempo_map`/`defaultTempo` and the bridge's copy of the map, and
  `PlayheadSync` reads positions as seconds when what plays holds no map. Found
  on the way and removed with it: the applications crate's samples editor held a
  scalar tempo that no client ever set. Filed then and dissolved the same day
  in `crates/clausters-document/PLAN.md` ("Which map a region in beats is read
  through"): no region of a multitrack holds beats, and the composite region
  that seemed to is a `form` leftover to remove ("A composite region is
  `form`'s tree inside the multitrack").

  **Phase 6 decided 2026-09-17 with the user: the tempo is the clock's, and a
  session is the context clocks are made in.** Nothing that *uses* a clock
  takes a tempo number; what takes one is a clock, or a structure that hides
  its clock. How several `tempo=` parameters got there, from `git log`: the
  session factories (`5ad93d53`) built the clock inside and exposed its one
  argument, `Timeline.from_pattern` (`97f41db4`) built a clock to run the
  pattern and exposed the same number, and `render` (`7cef02ed`) built an
  offline session and passed the factory's parameter through. None was
  designed; each copied the one before, in both clients.

  What is corrected, in Python and web:

  1. **`render` and `play` take no tempo.** Both take an optional clock and use
     a default one when none is given. Only `render` changes: today it takes
     `tempo=` and ignores its `clock=` when it renders offline.
  2. **`Session.nrt`, `Session.live` and `Session.embed` lose `tempo=` and take
     an optional `clock=`.** A session shows its clock; it does not hide it.
  3. **`Timeline.from_pattern` goes** (`fromPattern` in web). A constructor
     that runs a pattern to fill a timeline has no reason to be: an **event
     pattern** (a `Pbind`, not any pattern) is rendered like any playable. Its
     users move with it: `examples/transport/timeline.py` and its pages
     `timeline.html` and `sequencing.html`, `timelines.md`, the tests, the
     `docs/architecture.md` table, and `clausters.form`'s render
     (`form/render.py`, `form/render.ts`), which flattens a pattern through it
     -- maintenance of a frozen module, not new work in it.
  4. **A `Pattern` is not playable; an `EventPattern` is.** A `Pattern` is
     the definition of a generator, so it has no `play`. A new class
     `EventPattern(Pattern)` is playable and returns its `EventStreamPlayer`;
     `Pbind` (and every pattern that yields events) derives from it. Today
     `Pattern.play` exists on every pattern, so `play(Pseq([1, 2, 3]))` is
     taken and its player fails inside the routine, which `render` reports as
     an unrelated "empty render" (verified 2026-09-17). **`render` of a value
     pattern stays valid**: the verb is general, and rendering one generates
     its numeric sequence. Today it does not: `render`'s pattern branch calls `play`
     on **every** pattern, in both clients (`render.py`, `render.ts`), which is
     where the value pattern fails. The branch dispatches instead: an
     `EventPattern` is bounced through its player, and a value pattern
     generates its values without `play`.

  What stays:

  - **`Timeline(tempo=, tempo_map=)`.** A timeline hides its clock, and
    `tempo` is a constant map.
  - **`TempoClock(tempo=, tempo_map=)`.** It is the clock itself.

  Dropped:

  - **Converting an `OscScore` into a `Timeline`.** It runs backwards: a
    `Timeline` is the score together with the data it was generated from, and
    an `OscScore` is what is left once one is rendered.

  **A session is global, per context.** Today the ambient session is
  thread-local and set by `with session:` or `activate()`, and nothing ties a
  clock's timebase to the session it belongs to (a live session's own clock is
  built monotonic and switched to the sample clock by `lock_to`; a clock built
  inside the session stays monotonic; a timeline's hidden clock takes the
  ambient timebase once, on its first play). The rules:

  - **A session is switched with its context manager, on the same thread**,
    and the rules below hold for whichever one is in force. That is also what
    makes an offline session inside a live one simple, as
    `examples/editors/edit_multitrack.py` needs.
  - **`Session` takes `timebase=`**, because it initializes its clock.
  - **A live session's timebase is `SampleClockTimebase` by default.**
  - **A `TempoClock` made while a session is active is initialized with the
    session's timebase, and is kept in the session.**
  - **A render needs an offline session**, under the same rules. Its timebase
    is `LogicalTimebase` by default and is the only one possible: every clock
    made inside an offline session is on `LogicalTimebase`.

  **Settled the same day, point by point** (proposed and corrected with the
  user):

  1. **A clock does not change mode.** Its timebase is fixed when it is made.
     `lock_to` and `unlock` go (and `Session.lock_to_server` with them): a
     clock on the server's sample clock is a clock
     made with `SampleClockTimebase`, which is what `Session.live` does by
     default. `TempoClock.render` works only on a clock on `LogicalTimebase`
     and raises on any other.
  2. **A clock made with no session active** belongs to the default session
     (`main`), which works as a live session with no server of its own: its
     clocks are on `MonotonicTimebase`, as today. A sample clock is made with
     `SampleClockTimebase`.
  3. **`Session(clock=c, timebase=t)` with `c` on another timebase raises**,
     naming both; so does a `c` that already belongs to another session.
  4. **A `Timeline`'s hidden clock belongs to the session it sounds in.** On
     each play, if the active session is not its clock's, the timeline makes a
     new clock in that session, on its timebase, at the position it stopped
     at. Playing a timeline in one session while it sounds in another raises.
  5. **What makes a pattern an event pattern.** `Pbind`, `Pmono`, `Ppar`,
     `Pchain` and the other patterns that yield events derive from
     `EventPattern`. A list pattern (`Pseq`, `Prand`, ...) resolves its class
     when it is built: if every element is an `EventPattern`, so is it
     (`__new__` in Python, the constructor's return in TS). A list that mixes
     events and values is a value pattern, and playing it raises saying why.
  6. **A `Timeline`'s items**: `add` takes an `EventPattern` and refuses a
     value pattern by name.
  7. **`render` of a value pattern** returns the values it generates, a list
     in Python and an array in TS. An endless one needs `count=`, a number of
     values; `until` stays a time.
  8. **The endless guard moves to `render`**, since `from_pattern` goes: an
     `EventPattern` with no `until` raises after `MAX_BOUNCED_EVENTS` events,
     a value pattern with no `count` after as many values, and the message
     names the parameter to pass.
  9. **Documentation**: both clients' books (sessions, routines and clocks,
     timelines, patterns, render), and a `docs/decisions.md` entry, "The tempo
     is the clock's, and a session is the context clocks are made in", with how
     the parameters got there (the `git log` above).

  **Two more, found reviewing the above and answered by the user:**

  10. **A live session whose server does not answer the sample clock raises**,
      and says why: today `lock_to` falls back to wall-clock time without a
      word, and with a timebase fixed when the clock is made there is nothing
      to fall back to afterwards.
  11. **`Session.embed`'s default timebase is `SampleClockTimebase`**, as a
      live session's: it is real time too, and reads the sample counter in
      process.

  Also in the phase: `examples/editors/session.py` imports `Session as Server`
  and calls `Server.live(tempo=2.0)` -- it runs, but the alias reads as a
  server and the tempo goes with this phase. It has no page on purpose (it
  launches a standalone host; `clients/web/PLAN.md`), so its counterpart is
  checked rather than written.

  **Phase 6 landed 2026-09-17, in both clients**, as decided above. `render`
  plays on its `clock` (a clock of an offline session, or its own session at
  tempo 1.0) and generates a value pattern's values (`count`); the session
  factories take `clock=` and `timebase=`; `Timeline.from_pattern` is removed
  (`clausters.form`'s render walks an event pattern itself); `EventPattern`
  carries `play`, and `Pseq`/`Prand`/`Pn` over event patterns resolve to one;
  `TempoClock.lock_to`/`unlock` and `Session.lock_to_server` are removed, and
  `Server.sample_timebase` (which the web client already had, falling back to
  wall-clock time) raises when no server answers; a clock's timebase is
  read-only, a session adopts only clocks on its timebase that no other session
  holds, and a timeline's hidden clock is made per session. Found on the way,
  in the web port: in a page one thread runs every clock, so the session in
  force wins over a routine's own session only when the context was entered in
  that routine -- otherwise a session activated at top level took over the
  wakes of every other session's clock; both clients record the routine with
  the session. `examples/transport/sequencing.html` shared its clock's timebase
  with its timeline through `main.defaultClock`, which no longer passes a
  timebase on; it makes a session on that clock instead. `examples/editors/
  session.py` lost its `Session as Server` alias.

  **Decisions to take.** Fifteen questions raised while designing this entry.
  Each is **open**: the possibilities are noted, and where the user has stated
  a position it is recorded as a position, not as a decision -- several were
  asked out of context and may hold errors. **Each one has to be reviewed at
  the moment it is taken up**, in the context of the work that needs it,
  before anything is built on it. Where a paragraph above touches one of
  them, this list is its status.

  *Timeline*

  1. **A loop window shorter than a child.** What a parent does when its loop
     plays a child again while the child still sounds. Possibilities: restart
     the child (a retrigger); the child loops over its region that corresponds
     to the parent's window. **Decided 2026-09-17: the latter**, which keeps
     the hierarchy of playback, with the correspondence computed through
     physical time, since two logical times compare only in physical time;
     entering a child in its middle is decided above.
  2. **Changing a timeline's tempo while it plays.** Possibilities: an edit of
     the plan from that beat (what `set_tempo` does on a clock today); a
     performance adjustment that leaves the plan alone. Position stated: a
     timeline has no `set_tempo`, since its clock is hidden -- its tempo is its
     map, edited as data -- and `TempoClock.set_tempo` behaves the same
     everywhere. **Decided 2026-09-17 (Phase 5)**: an edit of the plan from
     where it is -- `map.truncate_from(position)` and `map.push(position,
     tempo)`, which pins the current instant because the beats before it keep
     the tempo they were played at. A bare clock's `set_tempo` is the other
     spelling, on a clock's own map.
  3. **What an item can be.** Possibilities: events only; events and
     timelines; also `Automation` and routines. **Decided 2026-09-17: a
     timeline schedules anything playable**; a child timeline and a routine
     each follow the rules decided above.
  4. **What a bare `TempoClock` remains.** For live coding with no structure:
     its map as plan or record, and whether it runs from creation or from
     `start()`. Position stated: a bare clock with routines is the most basic
     use, as it is today (`TempoClock(2).start()`), and a structure built on a
     basic one never changes how the basic one behaves; what a `Timeline`
     needs from a clock (a seek) is an addition. **Decided 2026-09-17** as
     stated; the addition is `TempoClock.locate`, above.

  *Server and transport*

  5. **Playing a score in real time.** Possibilities: a score player in the
     server following the transport (with a window feeder, id remapping, a
     rule for a locate into a sounding note, and a way to send and update a
     score); converting a score to a timeline of events. Position stated: no
     new server structure is created to play a score; a score converts to a
     timeline of events, which is simplest and shares the timeline's logic.
     **Decided 2026-09-17 (Phase 6)**: no score player in the server, and no
     conversion of an `OscScore` into a timeline either -- a `Timeline` is the
     score with its generation data, and an `OscScore` is what rendering one
     leaves.
  6. **Aligning clients.** *(Reviewed at Phase 3 and moved to Phase 5: no view
     uses the server's grid.)* What replaces `join_transport` and `quant` on the
     server's shared grid. Possibilities: remove the logical grid from the
     server; keep it as a secondary use case. Position stated: the server's
     fundamental service is a synchronized physical clock for all its clients
     -- each client already synchronizes with the server (`lock_to`), and
     clients synchronizing with each other on a common origin is not done --
     and the grid, if kept, must not read as the server's main function.
     **Decided 2026-09-17 (Phase 5): the grid is kept as the secondary case it
     is.** Nothing about a timeline on a transport goes through it -- the plan
     is in samples -- so `join_transport` and `quant` are left to the clients
     that phase-align on a shared origin (`conductor.py`, `sync.py`,
     `osc_responder.py`), and the books say the server's service is the
     synchronized physical clock. `T2` (the grid's origin on the transport
     axis, `crates/clausters-server/PLAN.md`) stays open and was not dragged in.
  7. **How a timeline goes on a transport.** *(Its name half decided
     2026-09-17, Phase 3: `gui.Transport` becomes `PlayheadSync`, since it keeps
     the views' playhead line in step with what sounds.)* The name of the property, `at=`
     (where the timeline's beat 0 falls on the transport), and what the verbs
     do there. Possibilities: verbs raise while following; verbs are the
     transport's commands. Position stated: `tl.play`/`pause`/`locate` work as
     the multitrack's playback does, the mode is a property of the timeline,
     and `gui.Transport` is renamed for what it does -- its new name is part of
     this decision. Several transports on one server is not part of it: it is a
     future direction in the `crates/clausters-server/PLAN.md`. **Decided 2026-09-17 (Phase 5)**:
     the property is `timeline.transport = server` (`None` for its own clock),
     the placement is `timeline.transport_at` in **seconds** of the transport's
     position, and the verbs are the transport's commands. The property was
     named to survive several transports: it holds the server today and one of
     its transports tomorrow.

  *Multitrack and views*

  8. **Regions in physical time.** The document places regions in beats
     today. Possibilities: keep beats; move to seconds, with a migration of
     existing documents. Position stated: a multitrack's base is seconds; the
     multitrack and the timeline are two paradigms that must not be confused,
     tempo in a multitrack only draws rulers, and a timeline editor is a
     separate thing. Open within it: how documents migrate.
     **Decided 2026-09-17 (Phase 4), and what it means** (the user): the
     original error was measuring *all* time on a base of beats; the fix is
     that everything is measured on a base of seconds and samples, the way the
     clients and the server already work. That does **not** mean a multitrack
     document cannot hold structures organized by meter and tempo: a tempo
     map, a meter map, a region whose contents are notes in beats, a timeline
     -- each is a structure the document holds, with its own beats and the map
     that takes them to seconds, placed in the container's time the way a child
     timeline is placed in its parent's. What stops is beats being the
     document's axis. So:
     - A region's position, length and fades, every automation point, the
       markers, the loop and punch spans, and a view's visible span and
       selection are in **seconds** (`timebase::Seconds`). `Beat` no longer
       measures anything a multitrack places.
     - The tempo and meter maps stay in the document, saved with the session,
       and are a musical structure it holds: a ruler draws them and a snap to
       bars reads them, and an edit of the tempo moves no region. Their entries
       stay at beats, which is how a map is stated. A view's `quant` stays a
       musical grid (the ruler's configuration); the snap an edit applies
       (`Rules::quant`) is a length on the axis of what is edited, so for a
       multitrack a grid already resolved to seconds by whoever holds the map.
     - *(Superseded 2026-09-17 by the user: a multitrack region holds no
       beats. The composite region and the window onto a node that suggested
       it are `form`'s tree left inside the multitrack document, filed for
       removal in `crates/clausters-document/PLAN.md`.)*
     - Session format **3**. A format-2 session is migrated once, in Rust
       (`session::migrate`, bound in both clients), converting every beat
       position through the map it saved, or through the reader's default of
       one beat a second when it saved none.
  9. **The widgets' `tempo=`/`tempo_map=` props.** Possibilities: keep the
     scalar as a constant map's shorthand; remove. Position stated: remove the
     current implementation; a ruler may later represent a timeline. The
     concrete case is the piano roll: `NotesEditor` converts a timeline's beats
     to samples with a tempo it invented, and the widget converts them back to
     beats with the same tempo sent as a prop. **Decided 2026-09-17 (Phase 3):**
     the axis prop is the map, sent from the structure (`timeline.map`, the
     document's) as a value in a message, and the scalar `tempo` and `beat_at`
     stop being how a view states one; the beats ruler of the roll and the
     multitrack stays. **And a ruler's units are its configuration** (the
     user): beats can be a unit a ruler is set to without any map, the same case
     as dB, normalized or bits -- the values a ruler shows are configurable in
     general, as long as the domains of the data are not mixed. A structure in
     beats draws its own beats through its map; a ruler set to beats over data
     that has none is a presentation choice, never the data's tempo. So the
     host's axis props `tempo`, `beat_at` and `tempo_map` stay as they are
     (the user, same day): they are **the ruler's configuration**, documented
     as props, and a function or a map handed to a ruler tomorrow is one more
     prop of it. What Phase 3 changes is that the client's views stop holding
     them, and take them from the structure when the structure has one.
  10. **`Editor` and `Transport` without tempo.** What they receive and where a
      conversion comes from. The problem: `Editor` is the base class of every
      editor and hands each one a beats-to-units conversion, needed by the
      notes editor (a logical structure on a physical axis) and the multitrack
      (a document in beats), and by no other; `Transport` needs one only to
      place the playhead line and read the server's position. It is to be
      decided under the fixed principle above, per structure edited.
      **Decided 2026-09-17 (Phase 3):** `Editor` and `Transport` lose `tempo=`,
      `tempo_map=` and `tempo`; a conversion is asked of the structure on each
      use -- `timeline.map` for a `NotesEditor`, the document's map for the
      multitrack (until Phase 4), and for `Transport` the timeline its `source`
      returns or the document it plays. A buffer's and a curve's editors have
      no beats ruler, since neither holds a tempo, and `edit()` loses its
      `tempo`.

  *Across*

  11. **One unit.** Beats per second (`TempoClock`, `TempoMap`) or bpm (the
      document), and where the other is converted. **Decided 2026-09-17
      (Phase 4): beats per second** in every API and in the document's own
      tempo entries (`Tempo::tempo`, migrated from `bpm` with format 3); bpm is
      presentation only -- a ruler's prop, a text field. The default a document
      that states no tempo is drawn at is `DEFAULT_TEMPO`, one beat a second.
  12. **`render(tempo=)` and `Session.nrt(tempo=)`.** What a session's tempo
      means once a timeline holds its own map. **Decided 2026-09-17 (Phase 6)**: neither
      takes a tempo; `render` takes a clock as `play` does, a session factory
      takes `clock=` and `timebase=`, and a render runs in an offline session
      whose only timebase is `LogicalTimebase` ("Phase 6 decided", above).
  13. **`Automation`.** Its place in the frame (a curve in seconds). The fix of
      its scalar conversion has landed.
  14. **What the work is called.** **Decided 2026-09-17 (Phase 7): it is
      called nothing.** No structure is the work, so the prose names the
      structure it means -- a `Multitrack`, a `Timeline`, a document, a
      session, a take -- and both "the piece" and "the composition" are retired
      as terms of art. CLAUDE.md, which licensed them, says so instead. A
      sentence that resists the substitution is a sentence that did not know
      which structure it meant, which is what the rename is for.
  15. **The web port.** The shape it must follow, written in
      `clients/web/PLAN.md`.

  **Closed 2026-09-18.** Every phase landed on 2026-09-17, in both clients, but
  the commit that closed the last one ticked the "piece" entry and left this one
  open, saying only that its remaining points were read here -- and nothing
  here said which. Re-read against the tree:

  - **The decisions.** Thirteen of the fifteen say *Decided* above. 13 is
    answered by its fix: an `Automation` is a curve in seconds, and the free
    that ends it is scheduled through the map at the routine's beat. 15 is
    answered by every phase having landed in both clients.
  - **The audit's defects, fixed by the phases:** `Playhead`'s clock-beat
    position (the `Playhead` is gone), the views copying and replacing a map
    (Phase 3), the multitrack editor's stale map (Phase 4), the scalar in
    `Automation.play`, `render(tempo=)` and `Session.nrt(tempo=)` (Phase 6), the
    bpm/beats-per-second split (Phase 4), and both offline defects (Phase 2).
  - **Not defects under the frame:** `join_transport` giving the clock the
    grid's single tempo (a bare clock's map is its own; a content map is a
    timeline's), and two clocks on one map started at different beats (each
    clock has its own access point; a tree of timelines plays on one engine).
    `form.element.tempo_map_of` still invents a constant map, and `form` is
    frozen and takes no work.
  - **Fixed the same day:** `TempoClock.map` and `TempoClock.dump` still
    described the map as a document's and a clock per lane as what an
    arrangement saves; both docstrings say what they are now, in both clients.
  - **One stands, and is its own entry now**: "A clock read from inside its
    own routine answers the physical beat", below.

- ✅ **A play onto a stopped clock is silent, and says nothing** *(found
  2026-09-05 by the user, pressing a button that did nothing)*.
  `editors/edit_notes` opened a session with `activate()` and never started it,
  so `play(timeline)` built a `Playhead`, scheduled the scan on a clock that was
  not running, and returned a healthy handle. No exception, no log line,
  nothing on the wire — the button simply did nothing, in both clients (the
  examples are fixed; the surface is not).

  The trap is in how the ambient clock is resolved. With **no** ambient session,
  `resolve_clock` returns `None` and `get_default_clock` starts one, precisely
  so an ambient play fires in real time. With a session activated, the same
  resolution returns *that* session's clock in whatever state it is in — so
  activating a session, which reads as claiming the ambient role, is what takes
  the guarantee away.

  Three answers, and the choice is a decision, not a fix: start the resolved
  clock the way `get_default_clock` already does; refuse the play by name; or
  leave it and have `TempoClock.play`/`Playhead.play` say once that the clock is
  stopped. Whichever it is lands in both clients, since it is one resolution
  rule in two languages.

  **Fixed 2026-09-27, by the first answer**, chosen by the user: an ambient
  play starts the live clock it resolves when nobody has started it, as the
  default clock always was. One door in each client (`main.play_clock` /
  `main.playClock`), which the free verb, `Stream.play` and `EventPattern.play`
  go through. A clock stopped on purpose stays stopped and the play says so
  once; an offline clock is left to its render; a clock handed in is taken as
  it is. By then `play(timeline)` no longer reached the trap -- `Playhead` was
  gone and a timeline starts its own clock -- but a pattern and a routine still
  did.

- ✅ **A composed signal window goes mute after the multitrack redefines**
  *(found 2026-09-04, by hand, running `examples/editors/composed.py` in the
  `C53` acceptance pass; not a regression -- nothing in the event-loop work
  touches this path. **That example was deleted with `FormEditor` on 2026-09-06**,
  so the steps below cannot be run as written; they are kept because the
  mechanism is what `O23` must answer.)*. Press the example's `draw` button, draw on the take, go
  back to `select`, edit the curve in the multitrack, walk the history, drag a
  clip, then press `draw` again: the drag no longer draws.

  **What it is not.** The button's label still flips, so the click arrives and
  the handler runs to the end. The `gestures` prop it sets is *kept* by the
  host -- measured, with a `/gui_query` before and after an `adopt` and an
  `undo`, both answering `{"drag": "draw"}`. The widget ids are stable
  (`View.widgets` is rebuilt only by `draw`, and a plain `Editor` never
  redefines), and `FormEditor.composed` only ever grows, so `composed[-1]` is
  the same editor throughout.

  **What it is.** Traced with a subscription printing every inbound event, the
  waveform widget **stops emitting anything at all** -- not a refused stroke, no
  `selection`, no `view`. The last events from it are before the multitrack's
  structural edits (`clip`, `layer`), which are what make a `FormEditor`
  redefine *its own* window through `GuiHost.define`:

      1010 view x35, 1010 'draw'      <- drawing worked here
      1010 selection x32
      1002 'layer', 1002 'points'     <- the curve, in the other window
      1004 undo x4, redo x4
      1000 'clip', 1002 'layer', 1002 'clip'
      1015 press/release/click        <- `draw` pressed again
      1000 'clip'                     <- and 1010 never speaks again

  **Where to look first**, and it is one query away: whether the host still has
  a widget under that id after the redefine (`GuiHost.query(1010)` answering an
  empty type would say the id was recycled out from under the composed window).
  One thing makes that plausible in this example specifically: the **same
  `extra` panel object** is handed to both windows (`extra=[bar]` on the
  `FormEditor`, `extra=self.extra` on the editor `open_signal` composes), so one
  tree is stamped twice and a redefine re-stamps it.

  **Moot as a bug from 2026-09-06, kept as evidence.** `FormEditor` was removed
  with the arrangement's turn (`crates/clausters-document/PLAN.md`), so nothing
  reaches this path any more. The entry stays because the *mechanism* is the one
  `O23` has to answer: a redefine frees a subtree and a window composed beside it
  goes on addressing ids inside it. Under a host that **reconciles** rather than
  frees, a widget whose identity persisted is never freed and the composed window
  never loses its id — which is the acceptance to write, and this is the case to
  write it against.

  *Closed 2026-09-14.* The example and `FormEditor` are gone, and the mechanism
  the entry kept for `O23` is answered: a def over an open window is reconciled
  by the host, so a widget whose identity persists is never freed out from under
  a composed window.

- ✅ **Re-cueing a pass makes the engine reject the notes already in flight**
  *(found 2026-09-04, in the log of a by-hand run of
  `examples/editors/multitrack.py` during the `C53` acceptance pass; not a
  regression -- the path is the same before and after that work)*. Press stop
  and play, or play twice, and the server logs one line per pass:

      WARN engine rejected node 1036 (duplicate ID, bad target or full table)

  The cause is understood and is the *example's* `silence()` doing what it
  says. A pass owns a group; the next pass frees it before starting its own, so
  that a clip dragged away stops sounding where it used to be. But
  `clausters.seq.Playhead.stop` only ends the **scan**: the `/synth_new`
  bundles already emitted inside the emission headroom (`Server.latency`, a
  quarter second) are in the engine's queue with a future timetag, aimed at the
  group that has just been freed. They arrive at a dead target and are refused,
  which is what the warning says.

  So nothing is wrong with the sound -- those voices were the ones being
  cancelled -- and what was wrong is that an ordinary transport gesture printed
  a warning that reads like a defect.

  **Fixed on the server's side, and none of the three ways first listed here.**
  Freeing the group a latency behind would let a clip dragged away sound for a
  quarter second, which is the thing `silence()` exists to prevent; withdrawing
  an emitted bundle needs a command the protocol does not have. What was
  actually wrong is the **message**: `NodeTree::insert` answered one `Err` for
  six unrelated refusals and the log lumped three of them into one sentence, so
  a race nobody could act on was indistinguishable from a fault. It returns a
  `clausters::node::Reject` now, and the log splits on it: a **vanished
  target** is `debug` ("the target is gone"), because the client aimed at a
  live group and the free won; a duplicate id, a full table, a full group, a
  non-group target and the root keep their warning, because each is somebody's
  mistake. The `/fail` broadcast is unchanged in shape and now names the reason,
  since a client's in-flight id has to come back either way.

- ✅ **A curve opens on no axis at all: the values flatten and the time
  rescales** *(found 2026-09-04, by eye, while running the throwaway prototype
  for `C52` over `examples/editors/edit_curve.py`'s own curve; the second
  symptom reported by the user on the acceptance pass — "the last point seems to
  autofit and changes its position relative to the others")*. The example builds
  a cutoff automation from 200 to 4000 Hz, `edit`s it, and after a few drags the
  curve read back is `[0.0, 0.446, ..., 0.523, ..., 0.909, ...]` — every value
  inside `[0, 1]`, and the frequencies gone.

  **One cause, two symptoms, and it is that the view declares no space.**
  `PointsView.build` (`gui/editing/points.py`) builds
  `bpf(id=..., points=..., label=...)` and nothing else, while `bpf` is explicit
  that values live in `[min, max]` — defaulting to the unipolar `0`/`1` — and
  that times span `[0, duration]`, *"omitting `duration` fits the last point"*.
  So:

  - **the value axis is `0..1`**, a curve of any other range is drawn with its
    points pinned to the top of the field, and the edit-back reports positions
    in the *axis*'s values, which the domain projects onto the automation as if
    they were the data's. One drag destroys the range, silently and
    irreversibly (the inverse restores the flattened state, not the original);
  - **the time axis refits on every edit**, so the last point is pinned to the
    right edge and moving it rescales the axis under all the others — which is
    what a hand at the window actually notices first.

  It reproduces in the shipped example with nothing else running.

  The web client's `PointsView` is to be read against this one before either is
  fixed.

  **Fixed 2026-09-04, and the answer was already in the tree.** The multitrack's
  clip body draws the same curves and had the rule — the break-points' range with
  a tenth of headroom, remembered per curve and only ever **widened**, one side
  at a time — so the question this was filed with ("which span, and what happens
  when a drag goes past it") was answered by using that rule rather than
  inventing a second one. `PointsView` now declares both ends: the value axis
  from the rule, and the time axis as the same rule with nothing to pad (the last
  point's time, never shorter than it has been). A curve dragged past either end
  widens it and stays where it was put; a point dragged down and back up leaves
  the drawing where it was.

  **The rule went to the shared core on the way** (`envshape::curve_axis`,
  `clausters_core_curve_axis` / `curveAxis`, `CORE_ABI_VERSION` 38), taken
  2026-09-04 by the user against the alternative of a helper per client: it was
  already written twice, once per language, and this made it a third caller. The
  reasoning for a *drawing* rule living in the core — the boundary usually
  keeping display out of it, and why this crosses it — is in
  `docs/decisions.md`. `exp=True` for a frequency-shaped span is **not** part of
  the fix: it is a display choice for a range nothing has asked for yet.

- ✅ **A clip that would not move, and the edit said it had** *(reported
  2026-09-03 by the user -- "not responding means it cannot be moved and cannot
  be split; selection works, the grips show" -- and found the same day by the
  lead they gave with it, a clip composed by a join; fixed the same day)*. The
  reproduction is `join`, then **undo**, then drag the clip the undo put back:
  the editor answers `True`, the crate applies the intent, and the clip stays
  exactly where it was. Nothing is refused, so nothing has a reason to show.

  The index maps a node id to **the object** an intent writes to, and
  `_set_placements` restores a placement by `add`ing it again -- a *new* handle
  for an old node. The id was stamped back onto it (that part was already
  right); the index was not told, so it went on naming the handle the
  restoration had replaced. Every later `place` on that clip moved a placement
  nobody was drawing. One line at the restore site (`Editing.index` over the
  handle that holds the node now), and its twin in TypeScript.

  It is the third time the same shape has been the bug: **the arrangement
  replaces objects, so anything keyed by object identity goes stale** -- the
  auto-fit hold (fixed by keying on the node), and the two doors that replace a
  handle (a lane change and a restore). The index's own comment claimed the
  opposite in as many words -- *"a re-derivation names the same nodes, so
  nothing here goes stale"* -- which is true of the ids and false of what they
  point at.

  **The rest of the editor was audited for the same shape and is clean.** The
  registries a draw rebuilds (`_clips`, `_lanes`, `_rolls`, `_patches`,
  `_lane_bases`, `_lane_members`) cannot go stale by construction; the two held
  by `id()` across edits -- `_expanded` (which aggregates are resolved into
  lanes) and `_patch_geometry` (a patcher's box positions) -- are keyed on
  **elements**, and an element is never replaced: a cut takes its placement, and
  the index deliberately keeps the element itself, which is also what stops the
  address from being reused under the key. Handles are what get replaced, and
  the two doors that replace one are the lane change and this restore, both now
  keyed on the node.

- ✅ **A window onto notes is a window while the session lasts and a copy once it
  is written** *(found 2026-09-03 by the user, right after the split shipped:
  "when a piano roll is split, is it still a window onto the original data?" --
  read the two roads in the document and they were not the same road; fixed the
  same day, the direction being the user's)*. Live, the two halves of a split
  shared one `Timeline`. In the document they did not: the notes were written
  twice, both halves claimed the same node ids, and reopening gave each half a
  timeline of its own.

  **Fixed by making the document able to say what the client already meant.**
  The crate learned a second kind of window (`SegmentSource::Node`) and a place
  for what two windows share (`Document::content`) -- the entry in
  `crates/clausters-document/PLAN.md` has that half. This side is the
  conversion: a timeline **more than one element holds** is written once as
  content and each reader as a window naming it; one that a single element holds
  is written exactly as before, because the table is for sharing and not for
  tracks. Reading gives every window over one node the *same* object, which is
  what restores the property that was lost -- reopening a cut piece hands the
  halves one timeline, so an edit through either reaches both and lengthening
  one brings back what the cut hid.

  Two things fell out of it and both are the same rule (*an intent names where
  the notes are*). A **note edit names the content node**, not the window,
  since that is where the notes are -- so the editor asks the conversion (which
  is what decides and what stamps the id) instead of keeping a flag; and the
  index maps that node back to any reader, since they all hold the one timeline.
  A timeline that **stops** being shared has its stamp taken off, or the first
  edit after a join would name a node the document no longer has.

  The decision behind the shape -- windows all the way, against a split that
  clones -- is in `docs/decisions.md`, and the clone stays written down as a
  verb worth having on its own (`crates/clausters-apps/PLAN.md`, `X9.1`).

- ✅ **Which edits a clip admits is asked of `form`'s classes, not of the data**
  *(found 2026-09-03 while chasing "the clip does not respond"; re-framed the
  same day with the user, whose reading is the entry; fixed the same day)*.
  `_apply_split` tested `isinstance(element, (Vector, Segments))` and refused
  everything else, on the ground that splitting "a pattern or an aggregate would
  have to say what half of an algorithm is". The ground was wrong and the shape
  of the test more wrong than the ground: **a clip is a view**, not a data type,
  and what it holds decides what it admits.

  **The element answers now.** `Element.window_start` says where it reads from
  (and in which unit it addresses itself), `Element.windowed` gives what the
  second half of a cut reads, or `None`. `Vector` answers in frames, `Segments`
  through the run's own `cut`, and **`Track` answers in beats** -- which is the
  piece that was missing: a track had no window, so two halves of one timeline
  would both have drawn its beginning. It has one now (`Track(timeline,
  start=...)`, the beats counterpart of `Vector.start`), and with it a roll clip
  **splits, joins and trims** by the same three verbs a take does. The one that
  answers `None` is a generator, and the reason it gives is not "never" but
  *render it first*, which is the change of state the model already has a verb
  for.

  What the window ripples into, and all of it is the same rule (*the window is
  the element's, the placement is the aggregate's*): rendering reads
  `Track.items()` rather than the timeline, the document carries the window in
  the body's opaque config beside `form: track` (so it round-trips and an undo
  restores it), the clip's `start` prop states it on the wire, and the roll's
  edit-back writes back **inside** the window and carries the notes outside it
  through untouched -- without that last one, editing a note in a split half
  would have deleted every note the other half held. Twin tests in both clients:
  the split, the join, the trim, the note edit and the generator's answer.

  **And the last shape landed on 2026-09-03**: a join of windows onto
  *different* timelines. It waited on the document being able to say it (see
  "A window onto notes is a window while the session lasts and a copy once it is
  written"), and what it took here was one unification rather than a second
  join: `_joined_element` reads the windows each clip *plays* -- its own,
  bounded by its placement -- as a run, and a run that turns out to be **one run
  of one source** comes back as the single window it was cut from (a `Vector`, a
  `Track`), which is what makes a join the inverse of a split. Anything else is
  a `Segments`, and `Segments` now places a run of **either** kind: it asks the
  run for its unit, and a run of windows onto timelines needs no instrument,
  because what it holds are events that carry their own. So the verb is written
  once for both kinds of contents, `_windows_within` is one method instead of
  two, and the cut takes a joined run apart into the windows it was made of
  whichever material they are onto.

- ✅ **`Segment` and `Segments` live in the arrangement and are general**
  *(found 2026-09-03, from the entry above; moved and generalized the same
  day)*. They were in `clausters/form/element.py`, which is what made a split
  read as an arrangement's capability and let two classes own an action that
  belongs to every structure with a time axis.

  They are `clausters.segments` now (and `clients/web/src/segments.ts`), and the
  move came with the generalization it was for. What is **general** is the
  arithmetic -- the order of the windows, where each starts inside the run, how
  long the run is, where a cut falls, what two runs make joined -- and it is
  written once in `SegmentRun`. What only the source knows turned out to be two
  hooks, which is what makes the subclasses thin: **how a position advances by a
  length** (`advanced`), because a window's `start` is in the unit the source is
  *addressed* in -- frames for samples -- while a length is in the unit it
  *measures*, and for notes the two are the same; and **what one window is
  played as**. So `BufferSegments` (seconds, frames, a buffer-reading event) and
  `NoteSegments` (beats throughout, the items inside the window) differ by about
  fifteen lines each. `form.Segments` is the element that *places* a run and
  asks it for its unit rather than stating one.

  The property that made this worth doing for notes as well: **a cut hides
  the notes, it does not delete them**, so dragging the edge back out brings the
  notes back exactly as it brings frames back -- which a destructive split of a
  timeline could never do. Twin tests, same calls in the same order
  (`tests/test_segments.py`, `clients/web/tests/segments.test.ts`).

  **What is left, and it is the split's own step:** the document stores a
  segment as samples only (`clausters_document::SegmentRef`'s source is a
  sample source, and `Body::Segments`' `duration_unit` is `Seconds` by
  construction), so a run of note windows has no way through the crate yet --
  nothing builds one from a gesture, and the next entry is where it will need
  to.

- ✅ **Two clips at the same onset are drawn as one, and neither can be
  addressed** *(found 2026-09-03 while reproducing the entry above; re-framed
  2026-09-03 after the user's reading -- the first framing had it as a question
  about drops, and it is not one)*. Overlapping placements are **legal and
  ordinary** on a track: two clips may share a lane, an onset and an end, and a
  piece says so all the time. What is wrong is only the picture. The lane draws
  members that start and end together as **one clip with layered bodies** -- and
  two members with no stated length count as ending together -- so the two
  become a single rectangle, and nothing can move, trim or select either of them
  on its own.

  That collapse is the roll's logic over placements it does not fit: stacking at one
  position is the same data seen twice in a piano roll, and it is two separate
  placements on a track. The rule is reading the *tree* (an aggregate's kind and
  whether its members coincide) where it should be reading the **view's** need:
  a lane shows placements, and overlapping ones are drawn overlapping -- offset
  in depth, or on sub-rows -- each keeping its own body, its own grips and its
  own hit. See "A view is configured by what it holds, and the arrangement is
  not the norm" in `docs/decisions.md`.

  *Closed 2026-09-14, superseded.* The rule that collapsed coinciding members
  into one layered clip belonged to `FormEditor`'s lanes, which were removed on
  2026-09-06. A multitrack's lane holds regions the document gives an identity
  each, so two regions at one onset draw as two overlapping boxes and each is
  moved, trimmed and selected on its own (`crates/clausters-document/PLAN.md`,
  `O21`).

- ✅ **A clip resized itself when a note inside it moved** *(found 2026-09-03,
  testing `composer.py` with `autofit=False`; fixed the same day)*. A placement
  that states no length is drawn *as long as its content*, so moving the last
  note of a phrase earlier shortened the clip it was in -- and with it the
  lane's extent and everything the shared axis is measured against. It is the
  third face of the auto-fit, beside the time window (the host's) and the
  pitch domain (this editor's), and it now goes through the same rule: while
  `autofit` is off, `_drawn_length` holds what the clip was drawn at. A stated
  length is the reader's own and is never held.

  The two derived quantities are one method now, `FormEditor._fit` (and
  `FormEditor.fit` in TypeScript): the derived pair widened by whatever that key
  has needed before, keyed by identity so it outlives the redefine that mints
  fresh widget ids. Grows rather than freezes, because a frozen value could not
  take content that legitimately arrived -- a roll can never be written above
  its own top line -- and growing is what makes it stable: an edge only ever
  moves outward, so nothing slides under the hand.

- ✅ **An OSC marker dragged in a roll changes the picture and nothing else**
  *(found 2026-09-02, auditing which data edits reach the history now that the
  edit stack is in; fixed 2026-09-02)*. The roll drew a lane of OSC markers and
  the host emitted `"osc"` when one was dragged, added or removed; no branch
  read it, the acknowledgement carried no correction, and the host went on
  drawing where the hand left the marker — the picture and the timeline
  disagreeing, silently.

  **The fix is the one the entry named, and the decision it was waiting on went
  the short way**: a marker is an event of the same `events` vocabulary the
  notes already travel in. The crate says so itself — an event is a position and
  a payload it never reads, "beats for a roll on the musical grid, seconds for a
  lane of markers" — so `NotesDomain`'s state stopped being *the notes* and
  became *the timeline*, and the two lanes became two gestures over it. Undo,
  the inverse and the acknowledgement came with the vocabulary, unchanged.

  **What a marker is as data is written once**, in `clausters.seq.item_data` /
  `item_from_data`, because the domain was not the only seam that needed it: a
  document wrote a timeline's items as `_plain(item)`, which for an `OscItem` is
  the *reference* that answers for it — so a piece with a marker **reopened
  with a note that had no parameters**. Both seams now write the same
  description, and a clang is what an OSC message and raw MIDI are placed as,
  which is what `Element.play`'s double dispatch had always assumed.

  **Two things the work turned up.** An item the edit did not touch comes out of
  a projection as *the same object*, matched by what it says rather than by
  where it sits — which is what keeps a message's arguments (and a note that
  only moved) whole across an edit that rebuilt the other lane. And
  `FormEditor._osc` had been dead since the composed roll took the drawing over:
  no clip body draws a marker lane, so the only roll that draws one is the
  dedicated view, which is why the branch belonged in the domain and not in the
  arrangement's editor.

  **Adding a marker in the lane is refused, and says why** — see the entry
  below, which is what is left of this one.

- ✅ **A marker can be added in a roll and not named** *(named 2026-09-02,
  closing the entry above)*. The lane's Ctrl+click adds a marker with no label,
  and a marker *is* the message it sends: with no address there is nothing to
  write onto the timeline, so the gesture is refused with the reason and the
  lane springs back. That is honest and it is not finished — what is missing is
  a way to **name** one, which is a host capability (a widget with no text entry
  cannot ask for an address) and not a client gap. Until it exists a marker is
  added from the script and dragged in the view. **Related:** the same missing
  entry is what a marker's *arguments* would need, and they are not drawn at
  all.
  **Closed 2026-10-08, in two halves.** The roll's half was settled by the
  user on 2026-09-07 (`crates/clausters-gui/PLAN.md`, "Messages are not the roll's to
  edit, and nothing else edits them"): the OSC lane is read-only, a press
  meant to edit it is refused, and an editor of messages is not a roll. The
  host's half -- the capability this entry said was missing -- is built: a
  **ruler** marker is named where it is put. A Ctrl+click puts it down with
  its number selected in a name typed in place; Enter, Tab or a press
  elsewhere gives it, and only then is `"markers"` reported; Escape takes it
  away unreported; a double click renames one (`gestures::naming`, the name's
  text and caret held as the view's `EditorProps::naming`, typed by the text
  field's own editing).

- ✅ **The score keeps a second history, and nothing joins the two**
  *(found 2026-09-02, in the same audit; fixed 2026-09-02)*. An engraved page
  was edited through `Score.undo`/`redo`, which walked a stack of MEI snapshots
  the engraver holds in Rust — a real history, and not the composition's. A
  window showing a lane and a page had two orders, and Ctrl+Z over it meant one
  of two different things depending on what the pointer was over.

  **The decision the entry named went to the first branch, and the reason is
  that a snapshot already *is* an invertible entry.** A page describes the score
  whole, the way a curve's points and a timeline's events do, so an edit records
  the MEI it produced with the previous one as its inverse: absolute,
  idempotent, no direction — the only shape a pile shared with other structures
  can carry. `O18`'s non-invertible slot was not needed and is not used here.

  So a `Score` registers in `Editing.of(score)` under the ``"score"`` vocabulary
  and **attaches itself as a participant**, which is the half that makes the
  order work in both directions: an undo made in a neighbouring window steps the
  page too, because the walk hands the step round everything registered rather
  than round the views. That walk moved to the context (`Editing.step` /
  `Editing.distribute`) so the editor and the score share it instead of spelling
  it twice — what it asks of a participant is `project_legs`, and a score
  answers it while drawing nothing.

  **The one thing it cost is a core symbol**: putting a state back needs a
  `load`, which the shared layer had internally and neither binding exposed
  (`clausters_score_load`, `JsScore.load`; `CORE_ABI_VERSION` 36 → 37, SemVer's
  tier already moved this cycle). It clears the shared layer's own stack, so one
  score has one history — and that stack stays for a caller with no editing
  context, which is a standalone host holding a page and nothing else.

  What is **not** here: a page does not redraw itself after a step, exactly as
  it does not after an edit — a caller re-engraves. A view that owns that is the
  score editor `N9` will need, not this entry.

- ✅ **A patch cord reports a change even when the cord is the one already
  there** *(found 2026-09-02, sweeping the "a no-op is not a change" class;
  fixed the same day, the other way round)*. `_apply_wire` wrote the two
  members' controls directly and then called `_changed()` unconditionally, so
  drawing the cord that is already drawn moved the version and told every other
  view to come into step with nothing.

  The entry asked whether to compare the controls before and after, or to give a
  cord its own intent. **Neither: the verb already existed and could not reach.**
  A cord's result is the two members' controls and the aggregate's declared
  buses — three `configure`s — and `configure` was a leaf's alone, so the one
  field the format has for an aggregate's own restrictions was editable by
  nothing. Widening `config`/`config_mut` to `Body::Aggregate` is the whole
  crate-side change, and the cord became an ordinary transaction: it undoes in
  one step, and a resend comes back refused like every other resend.

  It also uncovered the reason it *could* not be logged: **an aggregate's buses
  were in no format at all.** The cords survived a round trip (a member's
  controls are in its own config) while the buses they name did not, so a
  reopened patcher drew connections it could render none of. They ride in the
  body's opaque config now, the same door a `Track`'s restrictions use.

- ✅ **A redefine renumbers every widget, so anything a client keeps keyed by a
  widget id is silently reset** *(found 2026-09-02, chasing why undo/redo reset
  the zoom in `editors/two_windows.py`; the zoom itself is fixed in the host —
  the axis is keyed by the **window**, which survives — and this is the general
  case it uncovered)*. `Editor.draw()` builds its tree with `id=None`, so the
  host allocates fresh ids on every `define`, and a redraw of "the same window"
  names none of the same widgets: two consecutive `draw()`s over one composition
  gave `[10000, 10002]` and then `[10004, 10006]`.

  Everything *derived* survives that, because `draw` rebuilds it — `_clips`,
  `_rolls`, `_lanes`, `_signals`, `_patches`. What does not is **screen state
  the client holds by widget id**, and there is one today: `_edit_layer`
  (`editLayer` in TypeScript), which layer of a clip the hand is on. A
  structural edit puts it back to the default, and the code that reads it cannot
  tell — a missing key and "the default layer" are the same answer.

  It is worth an entry rather than a patch because the fix is a decision. Either
  the client mints **stable** ids (and then two editors on one host must not
  collide, which is why `base_id` exists and why leaving it to the host was the
  safe call), or a redefine ends with the client re-establishing what it holds
  by id, or that kind of state stops being keyed by an id at all. The host half
  of the same question is already answered and is the model: a timeline group is
  keyed by the **window**, not by a lane, which is exactly why the axis survives
  a renumbering. Whatever is decided is decided for both clients.

  **The class, since this is the third one:** a *content* change is not entitled
  to move what a person set. The window that closed and reopened on a redefine,
  the axis that zoomed back out, the sweep that vanished — all three were a
  redraw throwing away screen state, and all three are fixed. This one is the
  same shape with the client holding the state instead of the host.

  **Fixed 2026-09-02, and the decision is the third option: nothing outlives a
  drawing by holding the drawing's name for it.** Stable client ids were the
  obvious answer and are the wrong one — a widget id *is* the picture's name for
  a widget, and re-minting it when the picture is rebuilt is correct; making it
  stable would also mean the client allocating out of a namespace it shares with
  every other window on the host, which is why leaving it to the host was safe in
  the first place. So `_edit_layer` / `editLayer` is keyed by the **placement's
  node** — the arrangement's own identity, stamped by `to_document` and kept
  across a re-derivation — and the layer is asked for by the placement, through
  `Editor.edit_layer` / `Editor.editLayerOf`, which is a surface it did not have
  before (it was written and never readable, so nothing could notice it was
  being emptied).

  It is the same rule as the history one level down: **identity belongs to the
  data, never to the view.** Everything the editor *derives* — its clips, lanes,
  rolls, signals and patches — is rebuilt from the new tree and is right to be
  keyed by a widget id; anything that has to survive a redraw is keyed by what it
  is about. That is the sentence a future author needs, and it is now on both
  fields.

- ✅ **`button` takes no control, `toggle` takes no range, and behind both is
  the same unasked question: what kind of thing is a button?** *(named
  2026-08-23 by the user; answered and fixed 2026-08-24)*. Two concrete gaps
  and one design question they hang from. Both clients, one surface.

  **The question was answered by splitting the layer, not the element.** Press
  and release are the **primitives**, and everything else a pointer does to a
  button is composed from them: a click is a press and a release that landed
  inside, a double click is two of those inside a window. Those are *gestures*
  and belong to the gesture machine — so a "command button" never was a second
  kind of element, and `click` is not a mode. What a mode says is only **which
  primitive reaches the server**, which makes it a prop and leaves `button` one
  element. (`keys` stays the precedent for the instrument role that genuinely
  earns an element: it has pitch, velocity and voices; a button has none.)

  So `button` grew `mode`, in the two shapes a control signal comes in:

  - `"gate"` (the default, and what shipped before) sends `on` at the press and
    `off` at the release, so the value lasts exactly as long as the button is
    held — an `env_gen` gate, and what a `tr` ignores the tail of by definition.
  - `"press"` sends `on` and nothing after it: the bang.

  **A widget cannot make a value instantaneous**, which is the finding under
  the whole entry and the one thing the original text had wrong (it read the
  host's press-is-the-event as already serving a trigger). What is sent is
  *held* by whoever receives it. So `press` is a bang only against something
  that returns to zero on its own — a `rate="tr"` control, which the server
  resets after one block — or against a script, for which one `/gui_event`
  message *is* an event. Both clients **refuse** to build a `press` button over
  any other control rather than letting it be found by ear: it would leave `on`
  standing forever, which is a category error and not a preference. That
  refusal is the one place the widget reads a control's `rate`.

  This is also why there is no "gate rate" in SuperCollider and never was: a
  trigger needed a control type because the *server* has to do something the
  value alone cannot express, and a gate does not. The widget declares when it
  emits; the graph declares how the value is read.

  **`toggle`'s range turned out to be a pair, and `button` takes the same one.**
  Not `min`/`max`: a range is a span a widget is drawn over, and these are two
  discrete values. Both switches carry `on`/`off` (`1`/`0` by default), so a
  bypass at `0.0`/`0.7` or a mode at `1`/`2` is driven without a binding that
  scales — and `/gui_bind` needed no change, since the element already emits the
  final value. Pd's `tgl` and its settable `nonzero` is the precedent; the wire
  type follows the number (an `Int` while it is whole), so every reader that
  parses today's `1`/`0` as an int keeps doing so.

  `button` also joined `_from_control`, which was the first gap: it takes a
  def's control positionally like the other four, dropping the control's default
  rather than seeding a `value` it holds nothing in.

  Lands in: `crates/clausters-gui/src/host/elements/button.rs` and `toggle.rs` (plus
  `elements::switch_value`), both clients' `gui` modules, `docs/gui-protocol.md`
  ("The two switches, and what a press means"), the GUI page of both books.
  Tests: `tests/test_control_range.py` and `tests/gui-view.test.ts` — the button
  built from a control, the bang against a trigger, the refusal, the unknown
  mode, and the pair that is not a range; in the host, the press mode's silent
  release and the pair it was given. Example: `bind.py`, which grew the two
  buttons over two envelopes (checked by ear: `hold` sustains while held, `fire`
  blips once per press, neither through Python).

- ✅ **A button's event is read by hand, thirteen times: the callbacks are
  `on_press`/`on_release`, and `click` is the gesture over them** *(found and
  fixed 2026-08-24, taking the entry above; scoped by the user to leave the
  server half separate)*. `on_event(value)` delivers a control's value, which is
  right for a knob and is not what a button has: thirteen examples filtered the
  release out by hand, three of them defining the identical
  `press = lambda fn: (lambda value: fn() if value == 1 else None)`.

  **A button says two things at once, to two audiences**, and that is the whole
  design. Its **value** is a control signal, which `/gui_bind` forwards to the
  audio server without the script ever seeing it. Its **interface events** are
  what the hand did, and they take a road of their own: `"press"`, `"release"`
  — wherever the pointer came up — and `"click"` in addition when the release
  landed on the button. Three verbs in both clients: `on_press`/`onPress`,
  `on_release`/`onRelease`, `on_click`/`onClick`.

  **A binding swallows the value and never the command.** That is the load-
  bearing consequence and it is pinned by a test: an interface event is emitted
  straight to the script bound or not, because a command is not a value and has
  nowhere else to go. So one button drives a synth's gate *and* runs a script's
  action — which is what makes "one element serves both roles" true rather than
  merely asserted. `on_event` stays the raw stream and sees everything, so the
  two vocabularies are additive rather than a mode.

  **Where the click is decided**: in the gesture machine, not in the element.
  `Element::release` grew an `inside` argument that the machine answers with the
  same declared shape and hit slop `press` is filtered through
  (`gestures::element::inside`, beside `press` for exactly that reason). An
  element that re-implemented "landed inside" would be a second answer to a
  question the machine owns, and the ten other implementors ignore it.

  Lands in: `Events::and_interface` + `Element::release`'s third argument
  (`crates/clausters-gui/src/host/widget/element.rs`), `gestures::element::inside` and
  the interface road in `report`, `elements/button.rs`, both clients' host and
  handle, `docs/gui-protocol.md`, the GUI page of both books. Tests: the
  element's six cases and the machine's three (the click, the press slid off,
  and the bound button whose value goes to the server while the click reaches
  the script); in both clients, the tag routing, the cancellation, the raw
  stream still seeing everything, a redraw keeping the handlers, and clearing
  them.

  **Fifteen examples lost their filter** and two turned out to be wrong. Every
  command button in both clients now reads `on_click`/`onClick`
  (`bpf`, `patch1`, `score`, `score_from_data`, `composer`, `take`, `shell`,
  `workspace`, `recording_mapped`, `multitrack`, `bulk`, `panel`; and their
  pages). `pianoroll`'s `value == 1` stays: it
  reads a **toggle**, where 1 is the state and not the press. Checked by eye
  through `gui_panel`, which is wired both ways on purpose: a completed click
  prints the value, the three events and the handler; a press slid off the
  button prints the release and no click.

- ✅ **`gui_bulk`'s mode button flipped twice per press and came back to where
  it started** *(found 2026-08-24 while removing the hand-written filters;
  fixed with them)*. `toggle_mode(*_)` was wired to `on_event`, which fires for
  the press **and** the release, so the drag mode flipped to `draw` and back to
  `sample` before the hand let go — the button did nothing at all. It is filed
  here rather than folded into the entry above because of what it says about
  the surface: the missing verb did not merely cost boilerplate, it produced a
  defect that reads as correct in the source and that nothing runs. It is the
  second such find in this file's examples, after the curve drawn with a shape
  it did not have.

- ✅ **A control's range shadowed the operators of the same name, and the range
  did not belong there at all** *(found and fixed 2026-08-23, porting C42 to
  TypeScript)*. C42 gave `Control` the attributes `min`/`max`, and a `Control`
  **is a signal**: `min`/`max` on a signal are the binary operators
  (`freq.min(other)` composes a `BinaryOpUGen`). The attribute shadowed the
  method for *every* control, ranged or not — a control with no range set
  `self.min = None`, so `freq.min(2.0)` raised `'NoneType' object is not
  callable`. Nothing in the client called it, which is why no test saw it;
  TypeScript's compiler refused the override outright.

  The first fix was to read the range through `range`/`step` instead. The user
  rejected that as treating the symptom: if `min`/`max` cannot be written on a
  signal, it is because **they are not a property of one** — the range is how a
  *knob* is drawn, so it belongs to the widget. Removed from `control()` and
  from `GraphDef.port()` (which had none before C42 either), spelled on the
  widget in both clients, and only a Faust parameter still arrives with one,
  because `hslider` cannot be written without it. See C42, corrected.

- ✅ **A curve was drawn with a shape it did not have.** `Editor._body_for`
  handed `clip(points=…)` a list of already-resolved `(t, v, shape, curve)`
  quads, but a `points` argument of *tuples* is read as `(t, v, curve_spec)` and
  resolved — so the shape number was re-read as a curvature and the fourth
  element dropped. A linear segment (shape 1, curve 0) drew as the custom shape
  with curvature 1.0, and edited back the same way: an envelope changed shape by
  being looked at. Found by the web client's editor parity vectors, which
  compare the two clients' drawn trees; fixed by sending the flat form (kept
  verbatim), in `_body_for` and `_resync` both, and pinned by
  `test_a_curve_is_drawn_with_the_shape_it_has`.

- ✅ **`Editor._snap` is dead code** *(deleted 2026-08-26)*. It predates the
  document: the crate snaps a placement now ("the intent states where the hand
  put it and the crate snaps"), and nothing called this. The TypeScript port
  left it out rather than porting a method that runs nowhere, and that was the
  right reading — the two clients agree by the method being gone rather than by
  one of them carrying a copy nothing reaches. `quant` stays: it is what the
  editor tells the crate to snap *to*.

- ✅ **`guidef.waveform`'s `measure` is documented narrower than it is** *(fixed
  2026-08-26)*. The docstring offered `"peak"` or `"rms"` and described a stack
  as *two* waveform views; the host parses a space-separated set on any
  signal-family widget, and the editor's own signal view sends `"peak rms"` to
  one `waveform` — which is what its `layers` property is. The TypeScript
  builder's type was widened to the four spellings when the editor was ported;
  this docstring was the other half.

  **What it was actually saying wrong** is the reason it is worth a record: not
  that it listed two values instead of four, but that it told the reader a stack
  is *two views layered*, which is the one thing it cannot be — every view of a
  signal paints its own field before it draws, so the second hides the first.
  A reader following the docstring would have written the picture that does not
  work. The prose is now the TSDoc's, sentence for sentence, and
  `docs/gui-protocol.md`'s summary row (which pointed at a fuller section that
  was already right) names the space-separated form too.

- ✅ **A read left its timeout on the socket, and the next send inherited it**
  *(found 2026-08-21 by the user, resizing `gui_analyzer`'s window: the window
  died, and what died was the script — `TimeoutError: timed out` out of
  `synth.set` → `sendall`, not anything in the host; fixed the same day)*. In
  Python a timeout belongs to the **socket**, not to the call that set it.
  `OscTcpInterface._recv_into_buf` set one per read and never took it off, and
  `recv` walks its budget down to a remainder — so after a request that spends
  its budget the socket was left with *microseconds* on it, and the next
  `sendall` that could not complete at once raised instead of waiting. The
  client gives a send no deadline; it was holding a read's.

  **Why a resize is what found it**, since the sequence is the whole of the
  defect: the host asks the server for everything it has to redraw, the server
  takes a moment to drain, the script's send buffer backs up for an instant —
  and the example's control sweep, which should have waited that instant, died.
  The example was right and so was the host. Anything that sends while the
  server is busy could hit it, which is why it read as random.

  Fixed by restoring the socket to blocking in a `finally`, in both interfaces
  that set one (`OscTcpInterface`, and `OscUdpInterface.recv` for the same
  reason, where `sendto` is the one that would inherit it). The regression test
  is a fake socket that **refuses a send while a timeout is set**, which is what
  a real one does under a full buffer — it fails against the old code with the
  remainder still on the socket. `OscWsInterface` was already clean: its
  connection takes the timeout per call.

- ✅ **Following a recording has a class in the web client and a primitive here** *(named 2026-08-19, shipping the streamed overview: the reference client is the one that ended up with less)*. `/buffer_stream` sends the summary of what a take is recording, and both clients can subscribe (`stream_buffers`). What folds a report into a picture is `clausters_core::peaks`, bound here as `peaks_cache_write_buckets` / `gui.peaks_cache_stream_file` — the primitive, and the one shape that makes sense for a headless script: the cache file a `waveform(cache=...)` maps grows as the take does. The web client has `data.RecordingStream` on top of it, which owns a pyramid per take, tracks how far each was written and calls back on every report. Nothing here is wrong — but the ordering rule is that this client leads and the port follows, so the class is missing on the side that is supposed to have it first. What it would look like: an `OscFunc` on `/buffer_stream.reply`, a cache (in memory or on disk) per take, and `written` beside it; the one subscription per client is the constraint either way.

  **Ported 2026-08-21 as `clausters.data.RecordingStream`**, with the twin's
  surface — `open`, `peaks`, `written`, `on_report`, `stop`, `free`, `reports`
  — and the caches allocated at each take's full length and empty, so the axis
  does not move while it fills. The one thing that is genuinely different is
  **where the reports arrive**: this client's reply path is pulled, not pushed
  (`Server.request` reads the carrier and drops what it did not ask for), so a
  subscription sent over the command carrier would have no one listening. The
  stream sends `/buffer_stream` out of its **own `OscReceiver` socket** instead
  — the shape `_ensure_recycler` already uses for `/node_end` — and the reports
  land on the responder thread like every other `OscFunc` callback. That also
  settles the "one subscription per client" constraint in this client's favour:
  the stream is a different client from the script's own carrier, so a
  `stream_buffers` call beside it replaces nothing. `tests/test_recording_stream.py`
  drives it against a fake server and asserts the same claim the web client's
  `tests/recording.html` does — the cache the reports built and the cache the
  samples build are the same bytes. `peaks_cache_stream_file` stays: it is the
  right call when what you want is the file a `waveform(cache=...)` maps, and
  the book now says which is which.

  **`data.BusStream` and `data.TapStream` were the same defect and were ported
  with it** *(found 2026-08-21 doing this port, looking for where the class
  belonged; taken the same day at the user's instruction — the web shape is the
  better one, so the fix is to complete this client rather than to record the
  difference)*. The web client's `data` module holds three stream classes and
  this client had none of them: `/bus_stream` and `/bus_tapStream` are
  `Server.stream_buffers`' siblings and stopped at the subscription here too,
  so a script that wanted the newest value of a bus or the newest window of a
  tap wrote the responder and the bookkeeping itself. All three are now in
  `clausters/data.py` on one base (`_Subscription`): the receiver socket, the
  ack, the listener list and the two verbs that end it are written once, and
  each class adds only its command, its arguments and what a reply means.
  `TapStream.interleaved` carries the one piece of real arithmetic — windows of
  a stereo pair may differ in length, and what it pairs is the freshest sample
  of each, not their starts.

- ✅ **A session's source table was built from the material the script started with, so the second save wrote a file that could not be reopened** *(found 2026-08-17, tracing the GUI plan's "a reopened session draws less on every redefine" — which turned out not to be the host's)*. `composer.py`'s `save` named `buf`, the buffer read at startup. But reopening resolves each take into a **new** server buffer, so after one cycle the composition's takes are buffers 3 and 4 while the table still describes 1 — the document names sources the table does not contain, `resolve` finds no entry, and the take comes back with no material. On screen that is a waveform that vanishes on the second save/open cycle, with nothing said anywhere; it reads exactly like a redraw bug, which is where it was filed for a day.

  **Fixed in both places, because the example is not the only writer that can do this.** The example builds its table by walking the composition it is about to save (`takes_of`), which is the only source of truth for what material a tree currently holds. And `to_session` **refuses** a session whose document names a source the table does not cover, naming the ids: the table is caller data — what a location *means* is the caller's — but whether it covers the tree is checkable here, and it is the difference between an error at the moment of saving and a silent hole two opens later. A composition with no material still needs no table.

- ✅ **An element reads one thing, so two fragments over different material cannot be joined** *(named 2026-08-18 building the clip's join verb, which is where the model ran out; closed the same day, the user having said what the answer is: "it reads the segments belonging to different buffers as if they were one buffer -- it has to have a data structure that references several files and positions")*. The arrangement's elements each wrapped **one** object, so a join over one buffer worked (windows that continue each other) and a join over two had nothing to become.

  **`Segments` is that structure**: a list of `(buffer, start, duration)` read back to back — which buffer, which frame, how long. It is **not a sixth primitive**: it is the `Vector` primitive (a list at constant time) assembled from more than one window, and it keeps every property that made a window worth having. Nothing is copied, so cutting it apart gives back the windows it was made of; it plays as one thing (one event per segment, one instrument, each with its own window); it draws as one clip (one take per segment, over its own stretch of it — which is what the clip's wire change made sayable); and it saves and reopens with each segment naming its own source.

  Two things fell out of it and are worth keeping. The join's shape is a fact about the **material**, not a mode: one run of one buffer joins back into the single window it was cut from, which is what makes a join the inverse of a split rather than a pile of wrappers. And the **head of a cut is not rebuilt** — it is the element it was, with its placement shortened — so lengthening it again brings the other segment back, exactly as lengthening a trimmed take brings its frames back. That is the placement rule the whole layer rests on, holding over assembled material.

- ✅ **`Group` names two different things in one package, and one of them is the server's** *(named 2026-08-17 by the user while the round-trip entry was being taken: "Group is already taken by the server and differs from form")*. `clausters.Group` is a **node-tree group** — a server resource with an id, a target and an add action — and `clausters.form.Group` is the arrangement's **composite element**, a set of placed members with a concrete or logical kind. Both are exported from the package (`clausters/__init__.py` and `clausters/form/__init__.py`), so a script that imports from both gets one name silently shadowing the other, and prose about "a group" has to say which every time.

  **It is the arrangement's that should move**, not the server's: the server's name is scsynth's and is what every `/group_*` command, every reply and every book page already calls that thing. The document's own word for the arrangement one is **`set`** (`Body::Set`, with a `grouping` that is concrete or logical — and the crate already recorded why the discriminant is called `grouping` rather than `kind`), so the format has a name for it that nothing else in the project uses.

  **What a rename costs, so it is taken deliberately and not in passing:** the class and its module, `clausters.form`'s exports, the editor and the document bridge, the GUI host's own vocabulary where it names what it draws, the composition chapter of the client's book, the examples, `CLAUDE.md`'s arrangement-vocabulary section (which states "a `Group` has two **kinds**") and the web client when it ports the layer. It is mechanical but wide, and it should ride alone rather than inside a milestone about something else.

  **Fixed 2026-08-18, and it took the other two collisions with it** — because the same defect had three instances and fixing one would have left the package half-renamed. `Group` became **`Aggregate`** (not the `set` proposed above: `Set` collides with Python's builtin, and the document's word moves to the class rather than the class to the document's), `Buffer` became **`Vector`**, and `Event` became **`Clang`**. The two extra ones are the worse instances, in fact: each collided with the very object the element *wraps*, so the editor was aliasing `Event as FormEvent` beside `Event as SeqEvent` to keep them apart, and a `Buffer` wrapping a `Buffer` was a sentence that could not be written straight.

  The rename reaches **every end of every wire in one commit** — the Python classes and the `form/group.py` module (now `form/aggregate.py`), `Body::Event`/`Buffer`/`Set` in `clausters-document`, the `kind` strings of the saved format, the C ABI's fixtures, the GUI host, the parity vectors, both books and this plan. The saved format changed with no compatibility shim, which is what pre-1.0 buys. Recorded in `docs/decisions.md`, including where `Clang` comes from (Tenney's gestalt unit) and why neither SuperCollider's `Klang` UGen nor the C compiler is an objection to it.

- ✅ **A document's node ids are minted per conversion and stamped on the object, so two compositions number from 1 and collide** *(found 2026-08-17, checking the user's report that "in the examples there is a recurring problem with the ids"; the report was right and the cause is not the examples)*. `_Ids` (`clients/python/clausters/form/document.py`) numbers one conversion: it walks the root, takes `next` past the **maximum** id already stamped, and writes each assignment onto the element object as `_doc_id` (`ID_ATTR`). Two properties follow and only the first is intended. A second conversion of the same tree gives every node the same number, which is what the history rests on — an entry recorded against one conversion still names the right thing in the next. But numbering starts at **1 for every root**, so two arrangements built in one script both hold ids 1, 2, 3, and an element authored in one and used in the other carries a number a *different* element already holds. Measured, with no object shared between the two trees:

  ```
  t1 = Group([(0.0, a), (1.0, b)])  ->  ids 1, 2, 3   (a = 2)
  t2 = Group([(0.0, c), (1.0, d)])  ->  ids 1, 2, 3   (c = 2)
  t2.add(a, 2.0); to_document(t2)   ->  ids 1, 2, 3, 2
  ```

  **Nothing below catches it**, which is why it surfaces as a gesture that misfires rather than as an error: `_scan` reads the maximum and never notices an id it has already seen, so a duplicate passes conversion in silence; the crate resolves an intent to the **first** member whose id matches (`intent::find_member_mut`) while `Editor._index` keys `node id -> (owner, handle, element)` and keeps the **last**. Two writes, two different destinations, and on screen the clip the hand moved returns to where it was.

  **Distinct from the crate-side entry it looks like** — *"Two placements of one element share a node id"* (`crates/clausters-document/PLAN.md`) is one object appearing twice, and giving each placement its own element fixes it. This one is two *different* objects colliding, reached by ordinary authoring (material reused between compositions, two trees converted in one script, a library of takes), and no authoring discipline avoids it.

  **What the fix has to decide, and it is why this is recorded rather than patched:** ids are unique *within a document*, and today nothing owns that property. Enforcing it at conversion is cheap (a registry per document, a collision renumbered or refused) and is the Python bridge's alone; making the **crate** mint and validate them is the one that holds for every writer, including the host and a future web client, and it is the same question as "May one element be placed twice, and what does an intent name if it is?" (that plan's Open decisions). Whichever wins, uniqueness stops being an accident of the order things were converted in.

  **Acceptance:** the conversion of any tree yields ids that are unique in it, asserted over the collision above; and a document that carries a duplicate is refused with a message naming both nodes, rather than applied to whichever comes first.

  **Fixed 2026-08-17, in the two places the failure comes from.** The conversion **claims** each id for the object it first meets carrying it (`_Ids._owner`), and an object that turns up with an id another already claimed is renumbered past everything in the tree — so this client cannot produce the collision any more, while a tree converted on its own is numbered exactly as it always was and a second conversion of the same tree is identical. And the crate refuses what it can still be handed: `Document::duplicate_id` runs on **deserialization**, the one point every writer passes through, so a client, a host and a file all get the same answer without any of them remembering to ask.

  **What the fix had to be careful about, and it is the reason it is not simply "reject a repeated id".** One element *placed twice* produces a repeated id too, and refusing that would have settled the open question about what an id identifies by picking its "forbid" answer, from inside a check about something else. The line is what the two nodes **are**: identical nodes are ambiguous but consistent (the open question), different nodes are incoherent (this defect). Recorded in `docs/decisions.md`, with the C ABI asymmetry that came with it — `clausters_document_open` returns a null handle and carries no message, so the Python client names the collision itself once the handle comes back null, and only then.

  **The cost of renumbering, stated because it is real:** a log entry recorded earlier against the moved element's old number no longer names it. It happens only when material crosses between trees, the new number is one nothing else in the tree holds, and the editor re-derives its index from the document on every edit — so what is at risk is undo of an edit made *before* the crossing, not the current one.

- ✅ **Python type-checking workflow** *(the entry that opened this as "deferred" is kept as the record of why the answer is the shape it is)*. A first pyright run over `clients/python` surfaced ~730 findings that were overwhelmingly not bugs — missing-venv import noise, legitimate dynamic patterns in `tests/`/`examples/`, and runtime invariants a checker cannot model — so a strict gate would have cost annotation debt to buy nothing. What shipped instead is a **call-site check, not a type check**: `pyrightconfig.json` sets `typeCheckingMode: "off"` and turns exactly four rules back on (`reportCallIssue`, `reportIndexIssue`, `reportMissingImports`, `reportUndefinedVariable`), over the package, the tests and **both example directories** — which is the one thing nothing else catches, since no build ever reaches an example's call sites and CI runs none of them. The baseline is zero, so anything it prints is yours; the rule choice is explained in `docs/contributing.md` and the "run it after any Python signature change" instruction is in `CLAUDE.md`. Still open, deliberately: it is not in CI, and the package-source annotation debt a real `typeCheckingMode` would demand is unpaid.

- ✅ **A redrawn window kept its widgets and lost its handlers** *(found 2026-08-16, running the whole-loop example `gui_daw.py`: after pressing open, every button in the window was dead — including play, which read as "the reopened piece will not play")*. `GuiHost.define` on an already-defined root recycles the old subtree's ids and takes fresh ones; `_recycle_subtree` dropped the `on_event` callbacks with them, and `define` returned a **second** `WindowHandle` while the caller kept holding the first, whose name -> id map now named ids that had gone back to the pool. Any script that draws its own widgets beside an editor (`Editor(extra=[bar])`, which is a documented feature) lost them the first time the editor redrew — silently, since a dead button raises nothing.

  **The fix is the rule the handle's own docstring already stated** — *"widget name -> its current id, refreshed on every redraw"*: a callback and a name belong to the widget the name points at, not to the number it happened to carry. `define` inherits a named widget's handler onto its new id and refreshes the live handle **in place**, so one window is one handle while it is open. The web client moved with it, and each side has a test that delivers a real event to the recycled id and to the new one.

- ✅ **Play did nothing after a pass ran out** *(found the same day, same example)*. The transport **parks at the end** of a pass (`clausters.gui.transport.update`), which is what lets a pause resume where the music got to — so `at` is the end of the piece and a bare `play` starts there and sounds nothing until a `stop` rewinds. Correct as a transport and a puzzle as a button: the example's play handler rewinds when the transport is parked at the extent (`gui_daw.py` then, `composer.py` since the two merged on 2026-08-17). Left in the client rather than "fixed": a transport that silently rewound would make `play` and `stop` the same button, and the parking is what a pause is built on.

- ✅ **Undo works for clips and for nothing inside one** *(found 2026-08-17 by the user: "undo/redo works for clips, not for the clips' inner elements")*. Only the placement route goes through the crate's log: a note edit rewrites the timeline and a break-point edit rewrites the `Env`, both straight onto the arrangement, so neither leaves an entry and neither can be stepped back. Both *are* nodes of the document — that is what makes a note addressable at all — so the vocabulary is already there: the roll's edit is a `SetMembers` and the curve's a `Configure`.

  **It was implemented and then reverted the same day**, which is the finding worth keeping. Routing the two through the log took: minting **ids** for notes the payload cannot identify (the roll sends the resulting list, so order is the only information there is); putting the curve's break-points **into the document** at all, since a leaf's config named the automation and nothing else and there was therefore no previous value to invert; and teaching `_adopt` — the redo path, which adopts the whole document instead of replaying intents — to read a set's members and a leaf's config back out of it. All three are **reconciliation between two trees**, and they only exist because `clausters.form` is a parallel Python model that `_history` re-derives the document from on every edit. Building more of that is building on the thing that has to go.

  **Fixed 2026-08-17 with O13**, which is what the paragraph below predicted: once the document is *held*, an edit that writes the arrangement directly leaves it behind, so the two had to become intents and the reconciliation the first attempt needed turned out to be removable rather than payable. The roll's edit is a `SetMembers` keeping its ids positionally, the curve's a `Configure` over a config that now carries the points, and the redo path stopped adopting the whole document — it reports the intents it applied, so a redo projects them exactly as an undo does.

  **The original reasoning, kept because it was right about the shape and wrong about the price:**

  **So this waits for the one-tree refactor** — the open note at the foot of O12 (`crates/clausters-document/PLAN.md`): the editor holds one `Document` handle for the window's life and `clausters.form` becomes accessors over the crate's tree. The cost argument that deferred it is gone (an edit is 0.008 ms). Undo of what is inside a clip is then the ordinary case rather than a fourth reconciliation path, and it is what should force the refactor.

- ✅ **A redo moved the model and told the host to keep drawing the old position** *(found 2026-08-17 by the user: "on redo what is shown does not update, and it only updates on undoing again" — and, from the same cause, an undo queue that looked far shorter than it is; this is the **placement** history, the only one there is — see the entry above)*. Undo and redo reach the arrangement by different routes and only one of them kept the **drawn record**: an undo projects the crate's inverses through `_project`, which updates `_Placed.offset/.dur`, while a redo adopts the whole document through `_adopt`, which moved the handles and left the registry behind. A correction is read straight out of that registry (`_resync`), so every redo answered with the position the clip had *before* it — and the picture only caught up on the next undo, one step behind the history. The two paths now share `_redrawn`, which is the same reasoning `_project` already carried in its docstring, applied to the other route. The budget was never the issue (256 entries; twenty drags undo and redo exactly twenty times) — the log was right the whole way and the answer was wrong.

- ✅ **The curve on screen and the sweep in the air drifted apart from the first edit** *(found 2026-08-17 by the user, dragging a break-point in `composer.py`: "the glissando always sounds the same")*. An `Automation`'s `Env` is its source of truth, and what the lane synth actually reads is the **control buffer** `prepare` fills — once, at setup. So the edit-back rewrote the envelope, the next render scheduled the new curve, and the synth went on reading the old samples. `Automation.refill` is the missing door (non-blocking by default: it is called from a UI loop, and the fill is one command the server applies ahead of the synth that reads it), and `Editor._apply_points` calls it on every break-point edit — which is what the example's own claim, *the curve you draw is the curve you hear*, always said.

- ✅ **A drag pressed play: `follow` started a pass instead of following one** *(found 2026-08-17 by the user, dragging clips in `composer.py` after the merge: letting go of a drag started the piece)*. `Editor._follow_render` re-scheduled whenever `follow` was on and a destination existed — and a destination outlives a pass, since it is what the *first* play left behind. So every edit made after the first play started a fresh pass, from a stopped transport or from one parked at the end of the piece. What `follow` means is **what is sounding follows the edit**; starting sound is a transport action, and a window that plays itself is the thing the example's own comments rule out on the other route (nothing renders until play is pressed). The guard now also asks whether the transport is playing, and an edit made while stopped does what an edit made before the first play always did: it marks the composition, and the next play re-reads it.

- ✅ **A leaf's reference changed key between two saves, so what resolved once stopped resolving** *(found 2026-08-17 by the user, saving and reopening twice in `composer.py`: the second open lost the automation lane)*. `_body` wrote a leaf it has no body for as a **generator** node keyed `element`, while a real `Generator` writes the same node kind keyed `generator` — and `_element` reads only the second. So a hand-written `Element(automation)` came back as a `Generator`, and saving *that* wrote the other key: a resolver that recognized the material on the first open could not on the second, and the curve went frozen. One body kind, one key: the fallback writes `generator`, and `element` still reads for files already written. Related to but not the same as the crate-side entry about a leaf's *identity* (`crates/clausters-document/PLAN.md`) — that one is about the reference being `repr()`; this one was about which key it hides under.

- ✅ **A refused note edit sprang back with nothing attached** *(found the same day, same run: the notes on the pattern lane's clip flicker, jump and return)*. Refusing is correct — a `Sequence` over a `Pbind` is forward-only, its notes are a *rendering* of an algorithm, and the acknowledgement pushing the old notes back is what stops the host drawing the one the hand moved. What was missing is the **reason**, which the acknowledgement has carried since the wire grew it: without one the body teaches *sometimes it does not work* rather than *not here*. It now says to render the generator to a track to edit its notes. **The flicker itself is not fixed by this and is not the client's to fix**: the picture still follows the hand and snaps back, because nothing tells the host the body is read-only *before* the gesture — see the entry opened in `crates/clausters-gui/PLAN.md`.

- ✅ **The whole-loop example wrote a session no other writer could open** *(found 2026-08-17, merging `gui_daw.py` into `composer.py` and reading its source table against the crate's)*. The example wrote `"location": "/tmp/.../take.wav"` — a bare string — while `session::Location` is an internally tagged enum (`{"at": "file", "path": …}`). `to_session` passes the source table through **unvalidated** (`clients/python/clausters/form/document.py`: it is caller data, and the crate is the one that knows the shape), so the file was written happily and read back happily *by the example itself*, which resolved the field by hand. Handing it to the standalone host is what says it: `invalid type: string "take.wav", expected internally tagged enum Location`. So the example that exists to prove "a session written by this client opens in a host with no language attached" was proving the opposite, in silence, for as long as nobody handed the file over. Fixed in the example, and checked the way the claim is written — the host opens the new file and refuses the old one.

- ✅ **A frozen generator made a whole reopened piece unplayable** *(found the same day, merging the same two examples: press open, press play, `NotImplementedError`)*. A document names a generator and never carries one, so reopening a session somewhere the recipe is not held gives back the **reference** — a string. `form.render._emit_sequence` fell through to its "a sequence of raw values is data, not events" arm, iterating the reference character by character and raising, which takes the whole composition down over one lane. A frozen leaf is **structure**: it draws, it contributes its extent, and it emits no event — exactly what a `Vector` with no instrument already did, and what the crate's own frozen-generator decision says a host with no language shows. The same pass fixed its mirror image: a leaf that *is* resolved comes back as a `Generator` where the author wrote a bare `Element` (the conversion writes anything it has no body for as a generator leaf), and the two must flatten to the same events or a reopened piece would sound different from the one that was saved. Two tests pin both halves.

- ✅ **The two shared-transport examples could not run, and were silent when they did** *(found by running them, 2026-08-13)*. `sync.py` and `conductor.py` both opened by telling the reader to start a server by hand, so the first one raised `ConnectionRefusedError` on its first message; the conductor now `boot`s the shared server and the followers only connect to it, which keeps the subject (several *independent* clients meeting on one) while the file runs out of the box. Two more defects hid behind that: the followers each allocated node ids from the whole client range, so the server rejected every one of them as a duplicate (`Server(share=IdShare(i, 2))` is the mechanism that was there and unused), and `conductor.py`'s one-beat timeline drained after the first pass, freezing the printed positions — it loops now. Left as a note rather than a fix: two clients' *polled* positions differ by a few hundredths of a beat while each sample-clock tracker settles, so the print no longer claims they match.

- ✅ **A note edited in a clip's roll body never reached the arrangement** *(found 2026-08-13, reading `composer.py` against the editor)*. A clip's body is the `notes` element itself and it edits, but a body carries **no id of its own** — the host addresses the clip — so the drag arrived as `/gui_event <clip_id> "notes" …`, and `Editor.apply` resolved that tag against `_rolls`, a registry only `_draw_pianoroll` ever filled. In the multitrack view it was empty, so the message was dropped: the note moved on screen, the `Track`'s timeline kept the old one, and the next play sounded what was no longer drawn — the one edit-back that failed silently, since `"clip"` and `"points"` both resolve through `_clips`. `_clip_for` now registers what a roll body draws (for a **simultaneous** group, whose bodies layer in one clip, the member that carries the notes rather than the group), and the existing read-only rule still decides the rest: a generator registers too and its edit is refused where it always was. Worth noting against the entry below, which described this path as already working.

- ✅ **The same element placed twice is one name for two positions, and nothing says so** *(found 2026-08-14 by running the whole-loop example: a clip would not move, and the reason was two placements sharing a node)*. `Group([(0.0, take), (4.0, take)])` is the obvious way to write "this take, twice", and it is what `composer.py` did. But a node id is stamped on the **element object**, so both placements get the same one — `to_document` writes two members whose `node.id` is identical — and a `Place` intent naming that node is ambiguous: the crate applies it to the first match and the editor's index kept the last, so a drag on the second clip silently moved neither.

  Both examples now give each placement its own `Vector` element over the one server buffer, which is the right modelling and is what the layer's own vocabulary already says: an **element** is what a placement names, the *material* is what it wraps, and sharing material is not sharing an element. So the immediate bug is gone.

  **Settled 2026-08-17 by the crate's O14**: the node id belongs to the **member handle**, so writing the repeat is allowed and produces two windows with two names — for a leaf whose material the node *references* (a buffer, a generator, a pattern). An element carrying its material inside the node (an event, a track, a group) is refused, because two placements of one of those are two copies that diverge.

  **The reasoning as it stood before that, kept because the three answers are what the decision was about:** what is open is whether the model should let this be written at all. Three answers, and they are not equivalent. **Forbid it** — `Group.add` refuses an element already placed, which is a one-line check and an error message that teaches the distinction. **Copy it** — placing an element twice deep-copies, which is convenient and quietly makes two things out of what the reader wrote as one. **Name the placement instead of the node** — the intent addresses a member handle, which is the most faithful and the most expensive: `Place` naming a node is what makes it survive its siblings moving (the crate's own reason), and a member has no stable identity in the document today. Recording it as a decision rather than picking one here, because the cheap answer (forbid) and the correct answer (name the placement) point in different directions and the difference matters once a *library* of reusable material exists.

- ✅ **What a clip's edge means for an element that has not been rendered** *(found 2026-08-13; settled 2026-08-14 while building the whole-loop example, which meets all three of its questions at once)*. The record of what was asked is worth keeping, because the answer turned out to be **already decided** — by three separate decisions that nobody had read together. The question: the host clamps a dragged note into `[0, dur]` inside a clip and `Editor.apply` writes the result back, but the tree is **partially evaluated by design** — a generated element holds its notes as data, while a generator element is only *bounced* so the editor can draw it, so the notes on screen are a rendering of an algorithm and not the algorithm.

  **One sentence answers all three: a placement is a window onto an element, never a rewrite of it.**

  *Does clamping a bounced note change anything?* **No, and it must not pretend to** — which **O8** settled when it put a generator's last rendered result in the document as ordinary tree, with the rule that *a reader walks into it and an intent does not*, "because a rendering is not the composition and editing one writes over what the next render replaces". The editor already refuses such an edit, and since **O3** the refusal is visible rather than silent: the notes are pushed back as they still are.

  *Should a clip's length trim the generator's output, or materialize it?* **Trim** — which is what **C31** already decided a placement's length *is* ("a placement's length is what you hear of it", events past the end dropped through a copy, "a placement never rewrites the element it places"). Materializing is the layer's own change of state and it has its own verb, **render**; a resize gesture must not invoke it silently, because the two are different things a person does.

  *When a clip is shortened over notes that are still in the list, the host keeps them — does the model?* **Yes**, and it is the same rule again, now checked rather than assumed: shortening a four-note placement to two renders two events, the element still holds four, and lengthening it back renders four. Non-destructive and reversible, which is the four-layer table's own rule (an edit never writes a source) read at the level of a placement.

  What this leaves genuinely open is nothing — but it does leave a **capability** named: a gesture that *materializes* a generator into its rendered notes would be a real editing verb, and it belongs under "Future directions" as one rather than inside the meaning of a resize.

- ✅ **Ten examples play routines on a clock nobody started, and nothing says
  so** *(found 2026-08-15 while adding the server-side edit verbs to
  `buffer_edit.py`: the new cell printed nothing and changed nothing, and the
  cause was not the new code)*. `Routine(f).play(session.clock)` **queues
  forever** on a clock that is not running — `TempoClock.play` schedules and
  `sched` notifies, but neither starts the driver thread, and `Session.start`
  (or `run`) is what does. The routine sits in state `init`, no exception is
  raised and nothing is logged, so the failure looks exactly like silence.
  Eleven examples were written this way and three of them start the clock
  (`osc_destination`, `transport_freeze`, `gui_pianoroll`), which is what shows
  the idiom is right and the rest are wrong; `buffer_edit` is fixed with the
  work that found it, leaving **ten**: `spectral`, `wavetables`,
  `spectral_kernel`, `multichannel`, `typed_controls`, `pause_resume`,
  `convolution`, `graph_maths`, `boxes_library`, `spectral_cross`. Their
  audible half has never run. Two things to decide rather than one: the ten are
  a mechanical fix each needing an ear check, and separately **whether playing
  onto a stopped clock should stay silent at all** — a warning the first time
  would have caught all eleven the day each was written, and the ambient form
  (`Routine(f).play()`) starts its clock on first use, so the two doors already
  disagree about what a caller means.

  **Checked 2026-08-18, and the count is zero: the ten were never broken.** Every one of them is an **NRT** session that ends in `session.render(...)`, and `render` *is* a drive — it drains the queue in beat order without sleeping, which is what a stopped clock's driver thread would have done. All ten were run headlessly and all ten write audio (rms 0.04 to 0.20 over 1.5 to 6 seconds); nothing was mechanical to fix. What made `buffer_edit` fail was that it is **live**, and the entry generalised from it. The three examples named as proof that "the idiom is right" are live too, which is why they start the clock — so the pattern the entry spotted is real, and its population was one.

  **The other half was the real one, and it is taken.** Playing onto a stopped clock stops being silent at the one moment it can only be a mistake: a program that **ends** with a session's clock still queued and never driven prints one line on stderr naming `session.start()`, `session.run(seconds)` and `session.render()`. Not at `play` time, which was the tempting shape and is wrong — queueing before the drive starts is the normal way to build a score, offline *and* live, so a warning there would fire on almost every correct script. And only a **session's** clock: a bare `TempoClock` belongs to whoever built it (a transport, a test, another library object), and items left on its queue are that owner's business. `tests/test_session.py::test_a_score_left_on_a_clock_nobody_drove_says_so` runs both halves in a subprocess, since an exit warning cannot be observed from inside the program that would emit it.

- ✅ **Four UGen builders take their statics positionally, interleaved with real inputs** *(noted 2026-07-19 with M30's introspection work, not scheduled; moved here 2026-08-20 from the middle of the milestone list, where a pending item reads as done)*. Four `clausters.defs.ugens` callables take their **static** (non-signal) fields as ordinary positional parameters, interleaved with real inputs: `poll(trig, signal, label, trig_id)` — the worst, its `label` sits *between* two inputs — plus `disk_in`, `disk_out` and `pv_kernel`. `fft` and `conv` show the intended convention: statics behind a `*`, keyword-only, which makes their positional parameters line up with the wire exactly. Aligning the four would shrink the anti-drift exception list in `tests/test_session.py` to the three cases the wire genuinely forces (`EnvGen`, `SendReply`, `Dseq` — a variadic run last on the wire cannot be followed by a positional parameter in Python). It is deliberately **not** done as a side effect of the introspection work: it breaks the client's source API, so it belongs to a release that bumps the breaking tier.

  **Done 2026-08-26**, once the user settled the timing that was the whole of the deferral: nothing has been released, so everything that breaks rides the next one and there is no tier to wait for. The four now read `poll(trig, signal, trig_id=-1, *, label=...)`, `disk_in(chan=0.0, *, path, loop=False)`, `disk_out(signal, *, path, format=...)` and `pv_kernel(chain, *, mag, phase, params)`, so their positional parameters are the wire's inputs, in the wire's order, exactly.

  **The exception list is now empty and is kept that way**: `_WIRE_ORDER_STATIC_FIELDS_POSITIONAL` stays in `tests/test_session.py` as an empty dict, because its emptiness is the claim — the contrast test asserts the union of excuses is exact, so a new entry there would have to be written on purpose. What is left excused is only `_WIRE_ORDER_FORCED` (a variadic run last on the wire) and the panner family, whose `chan` the builder fills.

  **One of the four ran the other way, which is worth the record**: the web client's `pvKernel` already took its statics in an options object, so on that one it was the *Python* client that was behind — a reminder that the reference client is not automatically the correct one. The other three were positional in both and moved together.

  **The wire did not move**, and the parity vectors prove it rather than the argument: `gen-def-vectors.py` regenerated byte-identical, so this is a change of spelling in two languages and nothing else.

- ✅ **A `Source` for the other heavy props** *(noted 2026-08-23, with C46)*.
  The source object covers the signal family's samples, and the same shape is
  right for every other prop that carries a payload rather than a scalar: a
  roll's `notes`, a curve's `points`, a patcher's `boxes`/`cords`, a score's
  `display_list`. What stops it from being one change is that those are
  **normalized by their builders** (`_flat_points`, `_flat_notes`, `_flat_osc`)
  before the node exists, so a `Source` handed to one is flattened as if it were
  a list — while `data` reaches `node` untouched, which is the single expansion
  point C46 could use. Each of them needs its builder to let a source through,
  and `Source.set` needs the same flattening on the way back out (an edited
  structure rides as the JSON string its own `/gui_set` already takes). Worth
  doing when one of those props is next edited live from a script; until then a
  source there would be a surface that only half works.

  **Closed 2026-08-24.** A source now names a **structure** as well as samples
  — `source(points=…)`, `notes=`, `osc=`, `boxes=`, `cords=`, `display_list=`,
  one keyword per prop, under the same "exactly one way" rule the carriers
  already had — and every builder that flattens lets one through instead of
  flattening it (`_held`, the mirror of `_samples_arg`). The normalization is
  not duplicated: `_STRUCTURES` is the one table saying how each prop reaches
  the wire, `Source.props` calls it, and the builder calls the same function
  when it is handed a plain value, so both spellings put the identical flat
  list in the definition.

  What the carrier question becomes for a structure is *nothing to decide*: it
  rides in the prop it is named by, which is why `reload` refuses there — a
  structure holds its own payload and has nowhere to have moved from. The
  engraved page is the one that travels two ways, and the source hides it: a
  definition carries the display list as its five parts and a `/gui_set`
  carries the whole `display_list`, so `Source.set` picks the door rather than
  the caller.

  **A latent defect fell out of it.** `_rewrite_source` cleared *every* carrier
  key on the node it rewrote, which was right while a node could hold one
  source; a clip holds two (its take and its notes), and the first `set` would
  have cleared the other's prop. Each source now clears its own `slots()`.

  Shipped in both clients, case for case, with `notation.score_view` taking a
  page held as a source (it reads the page's size through `props()`) and both
  score examples driving their round trip through one — an edit reaches the
  definition too, so a re-open shows the score as edited rather than as
  engraved.

- ✅ **`render()` cuts every take's release, in both clients** *(found
  2026-08-28, measuring the first and last sample of every WAV the examples
  write, after a listener asked whether the test synths click)*. The free
  verb, on a pattern:

  ```python
  stats = render(Pbind(instrument="default", degree=Pseq([0, 4, 7]), dur=0.25),
                 path="take.wav")   # 33600 frames; last sample -0.0725
  ```

  A render ends at the score's **last event**, and for a pattern that event is
  the gate closing on the final note — so the file stops there and the
  instrument's release (0.3 s for the built-in `default`) is never rendered.
  The take ends on a step of -22.8 dBFS: a click, on every file the verb
  writes, and it loops badly. `dur=` does not reach this — its docstring says
  so ("ignored by the other kinds: their content sets the length") — and
  `until=` moves where the clock stops draining, not where the score ends.

  The examples work around it by scheduling their own closing event
  (`/node_free 0` a release after the phrase), which is the idiom
  `OscNrtInterface.render`'s own docstring recommends and is now what the
  offline ones do. But **the verb should not need the workaround**: a caller
  who hands `render` a pattern has said everything there is to say about the
  length. What the fix is, is a decision — a `tail=` argument with a default,
  a bounce that keeps rendering until the node tree empties, or a renderer
  that stops when the output has been silent for a window — and it is one
  choice for both clients, so it is written here rather than taken.

  `clients/web/examples/buffers/offline-render.html` is where it still shows:
  the page renders through the free verb where its script renders through
  `session.render()`, so its downloadable take still ends on the step.

  **Fixed 2026-09-27, by the first of the three**, decided by the user: the
  server cannot know what the caller means the take to hold, so the length is
  the caller's to say. `render(..., tail=1.0)` in both clients closes a
  bounce's score with an empty bundle `tail` seconds after its last one; `0`
  ends on the event. A def keeps `dur` and a binary score keeps the scsynth
  rule. (The page named above had already moved to `session.render()`, which
  renders the score as written, and keeps its own closing bundle.)

- ✅ **`OscEvent` and `MidiEvent` are not events, and the name promises a
  conversion that does not exist** *(found 2026-08-29 by the user, reading the
  three classes against each other while sizing the note-entry surface the
  engraving track needs; renamed 2026-08-30)*. Three classes share a prefix and
  nothing else.

  There is **no hierarchy**: `Event` is a `dict` subclass, `OscEvent` and
  `MidiEvent` are plain classes with two attributes and one, none inherits from
  any of them, and the only contract they share is `play(destination)` — which
  `Timeline`'s own docstring already names, and does not call an event: *"an
  item is anything that can render itself on a destination"*. `Event` is the
  only one of the three that carries musical time (`dur`/`delta`/`sustain`) and
  pitch; the other two wrap a raw payload and have no duration at all, which is
  why a timeline of them has no rhythm and why the MEI encoder skips them by
  asking for `midinote` rather than by asking what class they are.

  The second half is what makes the name actively misleading. **There is no
  conversion**: an `Event` never becomes an `OscEvent` or a `MidiEvent`, and
  those two are not an intermediate form of anything — they exist only to put a
  raw message on a timeline. Whether an `Event` sounds as OSC or as MIDI is
  **double dispatch on the destination**, not on the event: `Event.play` calls
  `destination.play_event(self)`, and the `Server` renders it as `/synth_new`
  plus a release while a `MidiServer` renders the same event as note on/off. So
  a shared `*Event` prefix suggests both a kinship and a translation step, and
  neither is there.

  The fix is the word the interface already uses: **`OscItem` and `MidiItem`**,
  which leaves `Event` as the only thing called an event — which is what it is.
  `MidiEvent.message` already reads as a message rather than as an event, so the
  attribute needs nothing. Both clients in the same commit
  (`clients/web/src/seq/timeline.ts` mirrors the two classes exactly), plus the
  `seq` pages of both books and the timeline examples. It **breaks the client's source API**, so
  like the positional-statics entry above it belongs to a release that bumps the
  breaking tier; whether the old names stand as deprecated aliases for one
  release is that release's call, not a decision this entry waits on.

  **Renamed 2026-08-30**, in both clients in one commit, with no deprecated
  alias: the old names are gone from `clausters.seq`, from the `seq` barrel of
  `clients/web/src` and from every docstring, comment and book page that named
  them, and the release that carries it bumps the breaking tier.

  The **piano-roll's lane carried the same word** and went with it. What the
  `pianoroll` draws below its grid is one marker per OSC or raw-MIDI *item*, so
  calling it "the OSC event lane" re-told the story the rename removed: it is
  **the OSC lane**, its contents are **markers** (the host already named the
  struct `OscMark`), and the prose says so in the host, both clients' `guidef`
  and `Editor`, `docs/gui-protocol.md`, the ADR and the two books. Two names
  moved with it — the web client's `OscEventSpec` is `OscMarkSpec`, and the
  theme colour `event_lane` is `osc_lane`, matching the prop it paints. The
  theme key is user configuration, so that one is a break too, and rides the
  same release.

- ✅ **Staging overwrote a library that was mapped, so refreshing the binaries
  killed a running process** *(found 2026-08-29 hunting a Python crash that left
  no output, and filed then as an unconfirmed hazard; **confirmed and fixed
  2026-08-30** when it happened again in the open — `scripts/refresh-bin.sh` was
  run while a window from `examples/notation/compose.py` was up, and that window
  died)*. `build_native.py` staged every artifact with `shutil.copy2(src, dst)`,
  which opens the destination for writing and **truncates it in place**. Any
  process holding the old file mapped — every Python that reached the package
  through `ctypes.CDLL`, and a running server or GUI host — is then reading
  pages that no longer exist and takes a `SIGBUS` on the next fault: a crash
  with no traceback, no message and no obvious cause, which is why the first
  occurrence was never identified.

  It was easy to hit precisely because refreshing the binaries is the
  *documented* thing to do before a manual test, and nothing suggested it was
  unsafe while something was open.

  Fixed with one helper, `_stage`: copy to a temporary in the destination's own
  directory, then `os.replace` over it. The rename is atomic and stays on one
  filesystem, so the old inode lives on for whoever still holds it and only new
  openers see the new file. All five call sites go through it (`stage`,
  `stage_binary`, the GUI host, the dependency walk, libverovio). The verovio
  *data* directory is still `rmtree` + `copytree` and has the same shape with a
  much smaller blast radius, since those files are read rather than mapped
  executable — left as it is, and named here so it is not rediscovered as a
  surprise.

- ✅ **Two views of one arrangement keep two histories, so an undo writes a state
  nobody was in** *(found 2026-08-30 by the user, arguing that an undo stack
  belongs to the data and not to the view; measured the same day)*. `Editor`
  mints its own history — `self._log = _native.Log()` per instance, and its own
  `_document` derived from the tree — and the web client does the same
  (`this.log ??= new Log()`). But the tree is shared Python (or TS) objects, so
  two editors on one composition edit **one** dataset through **two** logs. The
  code documents that arrangement as supported: `apply`'s own docstring says a
  poll loop may be shared "even one shared with a second editor (a dedicated
  piano-roll beside the multitrack, say)", and `open_pianoroll` sets the mode on
  the editor it is called on, so two windows *are* two editors.

  Measured, on a `Track` of two notes, A the multitrack and B a dedicated roll on
  the same arrangement:

  ```
  start:             [60, 64]
  after A (2nd->65): [60, 65]
  after B (1st->62): [62, 65]
  A.undo() first:    [60, 64]   <- B's edit is gone, and B never asked
  B.undo() after:    [60, 65]   <- a state that never existed
  ```

  `b.can_undo` is `False` after A's edit, so the second view cannot undo what was
  done to the data it is showing; and each history, stepped in its own order,
  reverts across the other's edits. **This is the exact failure the document
  crate placed its log to avoid** — `log.rs`: "a script editing the arrangement,
  *a second editor*, or a re-render would leave that log describing a document
  that had moved on, and undo would write a state nobody was ever in". The crate
  avoided it for the host; the client reintroduced it one level up by keying the
  log to the editor instead of to the data.

  **The fix is not "share the log between editors"**, or not only: what it
  exposes is that **the client's data has no owner**. The arrangement is loose
  objects and every editor derives its own document from them, so there is
  nothing for a history to belong to. That is the same hole as "The mapping
  exists and is private to the `Editor`" (Future directions) seen from the
  history's side, and the shape it wants — an editable structure that owns its
  model and its log, with views attached to it — is what the editor
  generalization is about. Whatever is built, **the rule is settled and is not
  what is open**: the stack belongs to the data, an undo in one view updates the
  others, and the "combinable stack" only ever combines *different datasets* open
  in one session, never views of one.

  A cheap containment exists in the meantime and is worth naming: one editor is
  one history, so a script that wants two windows over one composition today has
  no correct way to do it, and the honest thing is that the second window is
  read-only. Both clients.

  **Fixed 2026-09-01 by `O15`-`O19`** (`crates/clausters-document/PLAN.md`): one
  registry per editing context, holding one ordered pile, with the identity
  minted on registration — so an independent structure the client built gets a
  history with no composition behind it, and a `GuiDef` composing several
  editable subviews gets one order over all of them without a second mechanism.
  The containment above is gone: two windows over one composition are both
  editable, and an undo in either updates both.

  **What the fix had to include, and the measurement above did not say:** the log
  was only half of what an editor was holding. Each also derived its own
  `Document` from the same loose objects, so sharing a log alone would have
  stepped one history over two documents. The whole editing context moved to the
  arrangement (`clausters/gui/editing.py`), which is the "editable structure that
  owns its model and its log" this entry asked for.

- ✅ **An edit round-trips a note through the document, so a key the document
  cannot hold does not survive it** *(found 2026-08-31, by a crash while
  editing a note in a piece that had already played)*. A note's `Event` is not
  plain data once it has sounded: `Event.play` writes resolved values onto it,
  including its `server`. A roll edit states the lane as a `SetMembers`, whose
  member configs travel to the crate **as JSON**, so an event handed over raw is
  a `TypeError` in the middle of a drag. That part is fixed — the config is
  written through `leaf_config`, the same door `to_document` uses, which turns
  what it cannot serialize into a reference.

  **What stays open is what comes back.** `_project` writes the crate's
  effective config onto the element, so the key that left as a reference returns
  as one (`server` becomes `None`): the edit succeeds and silently replaces an
  object the author had put on that event. It is **better than it was** — the
  old rebuild-from-five-numbers dropped every key, the instrument included — and
  it is still a loss nobody asked for. The shape of the answer is that a
  projection should **merge** onto the event it already holds rather than
  rebuild it from the config, keeping what the document never claimed to carry;
  that is the same question as "what a leaf's config is *of*", so it wants
  reading against `O14` before it is written. **Both clients.**

  *Closed 2026-09-14, withdrawn.* The path it describes — a roll's lane stated as
  a `SetMembers` over `clausters.form`'s tree, written through `leaf_config` and
  projected back by `_project` — went with `FormEditor` and the form bridge
  (`O21`); none of the three exists. A note edited today is a timeline's, through
  `NotesEditor`, and never crosses a document.

- ✅ **The editor's bridge freezes a tempo and drops the clock's anchor, so
  the line and the sound disagree by whatever a `set_tempo` moved** *(found
  2026-08-30 with the entry below; measured the same day, before touching it)*.
  `Editor.beats_to_units` called `_native.beats_to_secs(self.tempo, 0.0, 0.0,
  beats)` — a straight line through the origin at a tempo **frozen at
  construction** — while `TempoClock` called the same function with
  `self._base_beats, self._base_secs`, the anchor `set_tempo` moves so that a
  tempo change has no discontinuity. `Transport.beats_to_samples` inherited the
  same scalar, and the host's line sweeps by *engine samples* from the anchor's
  origin, so the drawing is what has to agree with the clock.

  **Measured**, at 48 kHz with the tempo doubled at beat 2 (1.0 → 2.0 beats per
  second): a clip drawn at beat 8 sat at 384 000 units, which the line reached
  after **8.0 s** of wall clock, while the clock played beat 8 at **5.0 s** —
  **3.0 s** apart. The two halves were separable: re-reading the tempo live
  would still have left 1.0 s (the discarded base), and the frozen scalar was
  the other 2.0 s.

  **Three things the first reading of this entry got wrong**, found by auditing
  the call sites before writing anything:

  1. **The page had a third frozen bridge, and it did not go through the core.**
     `gui/notation/view.transport` converted with `beats * 1000.0 / tempo`, a
     division of its own where everything else calls `beats_to_secs`.
  2. **The host draws from a second copy of the scalar.** `ruler.rs`'s
     `beat_ticks` takes `tempo`/`beat_at` as props the editor sends on every
     draw, so the bar:beat labels came from their own frozen reading. That pair
     is an anchor at half strength — `beat_at` is a `base_beats` with no
     `base_secs` — so the wire could not express a moved anchor at all.
  3. **"The onset axis alone" was not true: the sound was frozen too.**
     `form/render.py` crossed a seconds length to beats with one scalar
     (`to_beats`), so in a `Sequence` a take's length decided the onset of the
     *next* member — every element after a tempo change shifted, audibly. The
     unit pass took a take's length off the *drawing*'s mapping, not off the
     timeline's.

  **Fixed 2026-08-31, as an addition rather than a change**, which is the shape
  the user set: a tempo curve and the functions that relate beats to seconds are
  new surface, and nothing that already worked in real time was to move.

  - **`clausters_core::tempomap::TempoMap`** — the piece's beat↔second map, the
    integral of `1/tempo` over the beat axis (Jaffe 1985's *time map*; the
    closed forms follow BPMTimeline, WAC 2016). Ordered segments, `Step` and
    `Linear`, with the seconds cached at every breakpoint, so a query is a
    binary search plus one closed-form evaluation — `Δb/T` for a constant tempo,
    `ln(T₁/T₀)/k` for a ramp. `T > 0` is checked at every edit, because that is
    what makes the map strictly increasing and therefore invertible. One
    implementation, bound by both clients (`clausters_tempomap_*` /
    `JsTempoMap`, `CORE_ABI_VERSION` 29) and reachable from the host, which
    already links the core.
  - **`TempoClock` gained the map and changed nothing else.** Two method
    bodies (`beats2secs`/`secs2beats`, same signature) and the *effect* of
    `set_tempo`, which appends a breakpoint instead of overwriting the one
    anchor. `beats()`, `start`, `stop`, `_run_rt`, `freeze`/`thaw`, `render`,
    `Moment` and all three stamping paths are untouched — they all go through
    those two methods, and a one-segment map computes the identical expression
    term for term. The three old fields stay as the last segment's cache, so
    the hot path is the same three float operations with no search: a running
    clock only ever reads its own *now*, which is always inside the last
    segment.
  - **New verbs, both clients**: `TempoClock.ramp_tempo(tempo, over)` /
    `rampTempo`, assignable `clock.map`, and a **time module**
    (`clausters.base.time` / `src/base/time.ts`) exposing the map and the beat
    grid — the same map read as a question about the piece, with nothing
    playing.
  - **The four frozen bridges now read the map**: the editor's onset axis, the
    transport's line origin, the page's milliseconds, and the flattening. Every
    length conversion that could take a position now does — `length_to_units`,
    `units_to_length`, `Vector.to_event`, `Segments.to_events` and the new
    `end_beat` — because a length in beats is not a duration and has none until
    it is told where it sits.
  - **`Editor.render(destination, clock)` adopts the clock's map** and redraws
    if it moved, so a view and the clock playing it cannot hold two answers.
  - **The server was not touched.** Verified: the Rust `TempoClock` struct is
    used nowhere outside the core, and the engine receives absolute samples and
    timetags. The one place a tempo scalar lives server-side is the shared grid
    (`/transport_set`, `beats_to_piece_samples`), and it stays scalar — a curve
    there would be tempo logic on the real-time side. The consequence is named
    rather than fixed: **the shared grid can only express an affine tempo**, so
    `join_transport` replaces the map with that one segment (joining a transport
    *declares the piece affine*), and a curved piece phase-aligns by sample —
    `follow_transport` takes a `tempo_map` and a `sample_rate` and reads
    `position_sample`, the seam `/transport_locateSample` already exists for.

  **The acceptance was that the suites pass with no test edited**, and they did:
  741 Python, the whole web suite, the Rust workspace, `npx pyright` at zero,
  clippy clean, the 14-configuration feature matrix, all three books. The tests
  added are the regression itself — the measured 3.0 s case, that the beats
  before a change stay convertible, that one tempo computes the affine
  expression, that a ramp is a logarithm and not an average — plus a Python↔wasm
  parity vector for the map. **One behaviour did change and is worth naming**:
  the web client's `flatten` now needs the core loaded, because it measures time
  with the shared map rather than arithmetic of its own.

  **The ownership question this did not take was answered on 2026-09-01 by
  being dissolved**, and the record of what it asked is worth keeping. It asked
  whether the map belongs to the clock (execution: lost on save) or to the
  document (the piece: saved with it). Neither: a `TempoMap` is a **value** on
  the beat axis, the peer of a `Timeline`, and a clock is the process that moves
  over one — see "A tempo map is a value, and nothing said so" below, which is
  where what shipped is written. What that leaves is not an owner but an
  **identity**, so a save can name one; the map serializes today and nothing
  references it yet.

- ✅ **`TimeUnit::to_beats` takes a length and a scalar, and no position**
  *(found 2026-08-31, auditing the call sites of the entry above)*.
  `crates/clausters-document/src/lib.rs`'s `TimeUnit::to_beats(length, tempo)`
  converts a length in seconds to beats with one number. Under a tempo that
  changes that operation is not imprecise, it is **undefined**: the same
  seconds reach a different beat depending on where they start. Its caller
  `Node::end(tempo)` already has the onset in hand (`self.offset + ...`) and
  simply does not pass it, so the fix is local — take the position, or return
  the end beat rather than a "length in beats". The crate would then need the
  map across the FFI, which is the same decision as who owns it. **The
  document's half is where a piece's tempo would be stored at all**, so this
  and the ownership question above are one piece of work.

  **Fixed** *(2026-09-01)*, and the FFI never came into it — which is what the
  ownership answer bought. `TimeUnit::to_beats` is gone; `Member::end` and
  `Body::relation` take a closure from `(onset, seconds)` to beats, so the
  caller who holds the map answers, and the crate stays a serde tree with no
  dependencies. `at_tempo(bps)` is the constant-tempo converter, so a caller
  that has one number says so at the call site. The crate's half of this entry
  carries the detail.

- ✅ **The clock's tempo read the ramp's destination instead of the tempo
  sounding** *(found 2026-08-31, writing the `ramp_tempo` example)*.
  `TempoClock.tempo` returned the affine cache's `_tempo`, which is the *last*
  segment's — so in the middle of a ramp from 1 to 2 over 8 beats it reported
  2.0 while 1.5 was sounding, and a map holding changes still ahead of the
  playhead reported one the piece had not reached. **Fixed in both clients**:
  the property is `map.tempo_at(beats())`, and `ramp_tempo` takes its starting
  tempo from the same read rather than from the cache. The cache stays exactly
  what it was — the anchor `tempo = x` re-hangs the map from — and its comment,
  which claimed it was a hot path that never searches the map, was corrected:
  `beats2secs`/`secs2beats` have always gone through the map, and the triple is
  read only by that setter. Nothing else moved: under a constant tempo the
  property answers what it always did, which is what the added test pins.

- ✅ **Every clock locked to one server built its own tracker of that server's
  clock** *(found 2026-08-31 by the user, asking why a ten-clock example takes a
  few seconds to start)*. `Server.sample_clock` returned a **new** reader on
  every call, so `TempoClock.lock_to` gave each clock its own UDP socket, its
  own model and its own background thread re-anchoring every 0.5 s — ten clocks
  against one server, ten trackers of the same counter. Measured before:
  locking ten clocks took **2.038 s**, all of it `warmup(n=4)`'s four anchors at
  a 50 ms gap ten times over, and the thread count went 2 → 12 and stayed there.

  **Fixed: one reader per server, released with the `Server`.** `sample_clock`
  builds it on first use and returns that one after; `lock_to` anchors and warms
  it up only when it is not already tracking; `unlock` **lets go rather than
  closes**, since another clock may still be reading it; `Server.close` releases
  it, and `release_sample_clock` also takes a dead reader off the server when the
  probe finds no master, so a failed lock does not leave one for the next clock
  to adopt. After: the first `lock_to` costs 0.203 s and the other nine
  0.0002 s together, one tracker, one thread — and against a `Session`, which
  anchors its own clock at construction, all ten cost nothing.

  **The web client had the same shape as a defect rather than as waste.** Its
  `Server` already held the reader, but `sampleTimebase` closed the previous one
  and replaced it on every call — so a second clock left the first holding a
  timebase over a **closed** reader. Same fix, same rule.

- ✅ **A unit or a shape is a string, not a constant to import** *(found
  2026-08-31 by the user: "nobody knows where those constants live, and they
  are simple options")*. `set_tempo(unit=…, curve=…)` and `TempoMap.env` took
  `BEATS` / `SECONDS` / `LINEAR` / `EXPONENTIAL`, which meant importing a name
  to pass an option — and the web client's entry point did not export them at
  all, so the same call could not be written the same way in both. **Fixed**:
  they are plain strings, the way `Env`'s `curve="lin"` and the editor's
  `ruler="beats"` already were. `"beats"`, `"seconds"` (`"secs"`), `"linear"`
  (`"lin"`), `"exponential"` (`"exp"`), or a numeric curvature. The constants
  stay as the canonical *values* `duration_unit` answers with, and left both
  clients' public exports. An unknown spelling is now **refused** rather than
  falling through to beats, which is what a silent `unit="second"` used to do.

- ✅ **Nothing in the web client says the core has to be loaded first, and the
  failure says nothing either** *(found 2026-08-31, porting the ten-clock
  example)*. Every core-backed call — `uniform`, `new TempoMap`, the beat grid
  — reads an uninitialised binding until `loadCore()` has resolved, surfacing
  as `Cannot read properties of undefined (reading 'rng_new')`. At a module's
  **top level** it is worse than unreadable: the module dies, and the page
  renders nothing and logs nothing. That is how `examples/editors/tempo-map.html`
  shipped in a state where it had never once run.

  **Fixed at the public entry points**: `core.ts` grew `coreLoaded` and
  `requireCore`, and the `Rng` constructor, the time module's free functions and
  a `TempoMap` **subclass** (its constructor, `anchored` and `copy`) call it.
  The message names the call and the fix, and says why a script needs no such
  line.

  The subclass rather than a `Proxy`, and that is a documentation constraint
  rather than a taste: TypeDoc documents a class and cannot document a `const`
  whose type points at the generated `.d.ts`, so a proxy silently cost the book
  `TempoMap`'s whole page. It also means every **public signature** naming a map
  has to name the exported one, not the glue's — `TempoClock.map`,
  `Editor.tempoMap`, `Transport.tempoMap`, `flatten`, `tempoEnv` — which
  `treatWarningsAsErrors` catches one at a time. The two are structurally
  identical (the subclass adds no member), so nothing else moved.

  Deliberately *not* fixed by loading the core inside `import`: the wasm is
  **3.2 MB**, and a page that only sends OSC over a socket should not fetch it.
  The internal modules that import the glue directly are left alone — they are
  reached after a session exists, which awaits the core.

- ✅ **A hand-made clock cannot find the ambient session, because `activate` is
  thread-local** *(found 2026-08-31 by the user, running a ten-clock example)*.
  `Session.activate()` sets `main.current_session` on the **calling** thread. A
  routine runs on its own clock's thread, so the ambient lookup there falls
  through to `current_routine.clock.session` — which `Session` sets on the clock
  it owns and which is `None` on any clock a user built. The failure is loud but
  misplaced: every note raises "no server to play on" from inside the clock
  thread while the clock goes on counting beats correctly, so what looks broken
  is the playing, not the wiring.

  `clock.session = session` fixed it by hand and was documented on the field, but
  nothing pointed there from `activate`, whose docstring says "anything created
  with no session named resolves to *this* session's server, clock and random
  root" — true on the calling thread and not inside a routine. Of the three
  candidates the middle one was taken, in both clients: **a `TempoClock` adopts
  the ambient session at construction**, so a clock built while a session is
  active belongs to it and nothing has to be assigned. What that pulled with it
  is the rest of the shape the user asked for — **a session holds many clocks**,
  one of which is the default: `Session.adopt` / `release` keep the list,
  `start`/`stop` reach all of them and `close` closes all of them, and `release`
  refuses the default. The thread-local is unchanged and still the resolution
  authority; what changed is that a hand-made clock no longer arrives at it with
  nothing to say. The trap itself survives wherever a client runs user code off
  the calling thread and the object was **not** built under the session — a
  narrower case, and the one `activate`'s docstring now names.

- ✅ **A repo example called a `Server` attribute that never existed**
  *(found 2026-08-31 by the user, running the example)*.
  `examples/editors/tempo_map.py` used `session.server.sample_rate`, which is not
  a thing — the spellings are `server.options.sample_rate` (the launch config)
  and `server.query_info().nominal_sample_rate` (what the running server
  reports). It crashed on the line that builds the `Editor`, past every printed
  number, which is why writing the example and running only its analytic half
  did not catch it. **Fixed** by taking `query_info().nominal_sample_rate`,
  which is the one spelling the page twin also has.

  **The whole class is closed now** *(2026-08-31, "fix them all, we never finish
  with the divergences")*. Nine files asked the sample rate two ways: seven
  Python examples read `server.options.sample_rate` while their page twins read
  `queryInfo().nominalSampleRate`, and the two `notation/score` pages read the
  audio context's own `raw.context.sampleRate` — the same number by a third
  door. All of them now ask `query_info().nominal_sample_rate` /
  `queryInfo().nominalSampleRate`, which is the one spelling both clients have:
  a page's engine is not a process anyone launched with flags, so the web
  `Server` has no `options` at all.

  **It was not closed: four sites survived the sweep** *(found 2026-09-04 by the
  user, running the example)*. `examples/editors/edit_notes.py` crashed on the
  same attribute the entry above is about, and the audit behind it found three
  more of the same invention — `examples/editors/edit_samples.py`, and both page
  twins (`edit-notes.html`, `edit-samples.html`, reading `server.sampleRate`) —
  plus two places that *taught* the spelling: the composition chapter's tempo-map
  snippet and `FormEditor`'s own usage docstring. The sweep had looked for
  `server.options.sample_rate`, the divergence it was chasing, and these four
  say something that exists in neither client, so they were never in the set it
  read. All six now ask `query_info().nominal_sample_rate` /
  `(await server.queryInfo()).nominalSampleRate`.

  **Nothing was ever going to catch it.** `pyright` runs with
  `typeCheckingMode: off` and four rules, none of which is attribute access —
  it reports zero on the broken tree and zero on the fixed one — and no CI job
  runs an example. The check is running it, which is what happened here.

- ✅ **`edit(buffer)` opened a window that could not draw on the samples**
  *(found 2026-09-04 by the user, running `examples/editors/edit_samples.py`)*.
  The example says "Alt+drag to draw" and the window only swept selections. The
  example was right and the editor was wrong: a navigable `signal` declares
  `{drag: select, shift: pan, ctrl: select, alt: select}` for itself
  (`SignalElement::gesture_map`), which has neither `draw` nor `sample` on any
  modifier, and `SamplesView.build` passed no `gestures` at all — so the one
  view whose purpose is writing frames opened with every writing gesture off.

  **The plan already existed, one builder over.** The standalone host builds the
  same view from a session file with `{"drag": "select", "alt": "draw", "ctrl":
  "sample"}` (`crates/clausters-gui/src/host/document/tree.rs`), commented there as "the
  plan, and it is three gestures rather than a mode". Two builders of one view
  disagreeing is the "why are these two programs not the same program" case, and
  the answer was a call the client never made. Both clients now declare that
  plan as `GESTURES` beside the view (they were identical in the defect, so
  there was no client-vs-client divergence to settle) — and `composed.py`'s
  button, which flips the *plain* drag between sweeping and drawing, still means
  what it meant.

  **The prose had lost three steps too**: both clients' `gestures` documentation
  listed `element`, `pan`, `select`, `select_box`, `locate`, `none` — no
  `marquee`, no `sample`, no `draw`, though `docs/gui-protocol.md` names all of
  them. A reader looking for how to draw would not have found it in the client
  they were typing against. Named in both now.

- ✅ **The random stream is `Rng` in one client and `_native.RngStream` in the
  other, and three of its verbs reach only one** *(found 2026-09-01, next door
  to the conversion audit — the same question asked of `base/rand`)*. The draws
  agree and the streams are the same core; what differs is everything around
  them.

  - The **class** is `Rng`, exported from the web index, and `RngStream`, living
    in `clausters._native`, behind the underscore. Two names for one type, and
    only one of them can be typed.
  - `seed(n)` is a free function in `base/rand.ts`; Python has no free spelling
    and the verb is `main.seed(n)` / `session.seed(n)`. The methods exist in
    both, so this is a convenience one client grew.
  - `current_rng`/`spawn_rng` are in `clausters.base.rand` and `currentRng`/
    `spawnRng` are at the web index — the export-depth question above, in the
    module next to it, and it is decided the same way.

  Not folded into the entry above because the class name is a different kind of
  defect: publishing `RngStream` under that name would settle the reach and
  leave the two clients calling one type two things. Whichever name wins, both
  say it.

  **Fixed** *(2026-09-01)*. `Rng` won, and not by preference: the Rust type is
  `clausters_core::rng::Rng` and the wasm binding already spells it that way, so
  `RngStream` was the odd one of three. Renamed with no alias, and published —
  `clausters.Rng`, `seed`, `current_rng`, `spawn_rng` at the top level, matching
  the web index name for name; `next_f64`/`next_below` stay in
  `clausters.base.rand`, which is where the web keeps `nextF64`/`nextBelow` too.
  The free `seed(n)` is the default session's, the same verb `main.seed`/
  `session.seed` already were.

  One method went the other way in the same pass: `Rng.next_u64` is now
  `_next_u64`. It had no web counterpart, and once the class is public that is
  a one-sided surface — `spawn` is the supported way to derive a stream and was
  its only caller. Same rule as the two conversions above, applied to a method
  rather than a module.

- ✅ **Three conversions are public on one side and private on the other**
  *(found 2026-09-01, auditing every conversion name after the mel/bark pair
  was added — the user asking whether any had been left in an `a2b`/`b2a`
  shape; all three closed the same day, two by cutting and one by lifting)*.
  The naming came back clean and the audit turned up something else.

  **On names there is nothing to fix**, and it is worth writing down so nobody
  re-opens it: the client uses three forms and each is the right one where it
  sits. `<from><to>` with no separator is SuperCollider's for value conversions
  (`midicps`, `cpsoct`, and now `cpsmel`/`cpsbark`); `a2b` appears exactly twice,
  as `TempoClock.beats2secs`/`secs2beats`, which are sclang's own method names
  for those two; everything else is `a_to_b`/`aToB`, which is ours and is applied
  consistently (`beats_to_units`/`units_to_beats`, `env_to_points`/
  `points_to_env`, `samples_to_blob`/`blob_to_samples`). The one thing a reader
  pays for is that sclang itself has two conventions, so one line can hold
  `clock.beats2secs(b)` beside `secs_to_samples(s, sr)`.

  **What is actually wrong is reach, not spelling**, and it is the same class as
  the mel/bark entry below — a capability that exists in both clients and is
  reachable in one:

  - ✅ `beats_to_secs`/`secs_to_beats` were exported from `base/timebase.ts` and
    existed in Python only as `_native.beats_to_secs`, behind the underscore.
  - ✅ `patch_to_widget` was `patchToWidget`, exported, in TS and
    `_patch_to_widget`, private, in Python.
  - ✅ Export **depth** differed for what both do have: `bar`, `beat_in_bar`,
    `quant_delay`, `secs_to_samples`, `samples_to_secs` and the whole `builtins`
    module were top-level in the web index and sub-module-only in Python, which
    is why the two halves of `views/rulers` imported the same calls from
    different places. **Decided upward** *(2026-09-01)*: the web's depth is
    right and Python lifts. The package's own docstring already carried the
    rule — the top level holds what you name while writing a piece, and a
    family too large for a flat namespace is named through its module — and
    both halves of it point the same way here. Five grid conversions are named
    while writing a piece; sixty numeric builtins are the enumerative case, so
    `builtins` is lifted as a **module** (`clausters.builtins`, which shadows
    nothing — the client's own `builtins.py` already imports Python's as
    `_py`), exactly as the web index spells `export * as builtins`. Nothing
    moved in the web client. The example's two halves now open with the same
    import and make the same call.

  **The first two closed downward and the third upward** *(2026-09-01)*, and
  the first pair is the finding worth keeping. The reflex on a one-sided surface is to publish it on
  the other side; asking first whether it is of general use answered no twice.
  `patch_to_widget` takes the internal `{boxes, cords}` model, and its only
  callers in either client are the two `widget()` methods of `DefPatch`/
  `GraphPatch` — a user holds the patch, not its parts. The affine pair takes
  the anchor triple `(tempo, base_beats, base_secs)`, which is a clock's own
  state, and **under a changing tempo the affine form is the wrong answer** —
  the same stretch of seconds reaches a different beat depending on where it
  starts, which is the defect the `to_beats` entry above is about. Publishing it
  would have handed out the bug the map exists to prevent. Both are now private
  in both clients; the parity test that used the affine pair calls the core
  directly, which is what it was actually comparing. The contrast that settles
  it: `secs_to_samples`/`samples_to_secs` **are** general — a caller holds a
  sample rate — and both clients publish them.

- ✅ **Nothing checks that a pair of examples makes the same calls, and a hand
  audit does not scale** *(found 2026-08-31, trying to answer "corregilos
  todos")*. 61 Python examples have a page twin and the non-divergence rule says
  each pair is one example in two languages — same calls, same order — but the
  only thing enforcing it is someone reading both files. Every divergence so far
  was found by accident, one at a time.

  A naive checker does not work, and it is worth recording why before anyone
  writes it again: comparing the method names each file calls reports **59 of
  the 61 pairs**, nearly all of it platform noise — `Path`/`mkdir` against
  `createElement`, `sleep` against a timer, `mul`/`div`/`neg` where TypeScript
  has no operator overloading, `seq.Pbind(` against a bare `Pbind(`, and
  `live`/`embed`. Filtering to names the two clients actually export helps and
  is still not enough: `min`, `now`, `round`, `get` and `send` are both
  platform verbs and client methods.

  What a usable one needs is the pair's *ordered* sequence of calls on the
  client surface, with a **declared table of idiom pairs** (`live`/`embed`,
  `session.page`/`session.live`, `map.env`/`tempoEnv`) — the same table
  `docs/bindings.md` keeps for the ABI, applied to the examples. Until it
  exists, the honest statement is that only the sample-rate class above has
  been swept; the rest of the 61 pairs are unaudited.

  **One real one turned up while measuring**: `views/rulers.py` printed the beat
  grid and the mel/bark conversions and its page printed neither. Fixed for the
  grid, which both clients export; the mel/bark half exposed a **missing
  surface** — `hz_to_mel`/`hz_to_bark` are in the core but reach no public name
  in either client, which is why the script was going through `_native`. Written
  down rather than improvised into the page. **That half is done**
  *(2026-09-01)*: the four are `cpsmel`/`melcps` and `cpsbark`/`barkcps` in both
  clients, following SuperCollider's `<from><to>` conversions rather than the
  core's `hz_to_*`, which stays because it is what the host's ruler calls. They
  are the one builtin family in **f64** — no UGen computes a mel, so there is no
  f32 result to match — and the wasm binding grew the four exports the C ABI
  already had, which closes four `gap` rows in `docs/bindings.md`.

  **Done** *(2026-09-05)*. `scripts/audit-example-pairs.py` reads both files of
  a pair and diffs their ordered call sequences; `docs/example-parity.md`
  carries the three tables it is read against — the pairs whose paths do not
  match, the examples with no twin, the idiom table, and per pair what one side
  says alone. The naive checker's cost above is what the script's length buys
  off: platform receivers and bare builtins never enter a sequence, list and
  string methods drop when the receiver is something the file built as a list,
  and the arithmetic TypeScript spells as `.mul()` drops **by arity on both
  sides** — a rule that can miss a difference but cannot invent one. TypeScript
  7 ships no JavaScript compiler API and this repository vendors no parser, so
  the page half is read by a scanner that knows just enough syntax to place a
  call.

  **What the sweep found, over 68 pairs**: five `basics` pages and three others
  were a *different program* from their script (live where the script renders a
  score offline, a control panel where it runs a timed tour, two examples in one
  page); `views/recording.html` was being read against the wrong script;
  `panels/piano.py` had no page at all and now has one; `editors/composer.html`
  gained the save/open its own note said it lacked; `panels/stack.html` logged an
  undefined name left by the `rest` → `payload` rename; `editors/bpf.html` played
  the curve it had replaced. Two client defects came out of it: the web
  `Server.close` left a booted engine running where the reference client's stops
  the process it launched, and the wasm `TempoMap` had no `segments()`
  (`tempoSegments`, beside `tempoEnv`, for the same reason).

- ✅ **The map is append-only, so a tempo gesture cannot be written before a
  change already planned** *(found 2026-08-31, testing the fix above)*.
  `TempoMap.push`/`ramp` refuse a breakpoint at a beat below the last one, and
  `TempoClock.set_tempo` anchors at `beats()` — so **a second ramp
  called while the first is still running raises `ValueError`**, and so does a
  `set_tempo` on a clock holding a piece's map with changes ahead of the
  playhead. Live tempo gestures are exactly the case where the map has a future,
  and they are the case that fails.

  The mechanism for it already exists (`truncate_from`), so the fix is small;
  what has to be decided first is **what a live gesture means against a written
  tempo**. Truncating says a gesture discards whatever was planned after it,
  which is right for a performer and wrong for a rehearsal against a fixed
  score. That is the ownership question again (`clock.map` as execution vs the
  document's tempo), so it is decided with it, not before. Both clients, and
  the "written at now" entry below is the same surface.

  **Fixed** *(2026-09-01)*, and the ownership question settled it by
  dissolving. A tempo map is not owned: it is a **value on the beat axis**, the
  peer of a `Timeline`, and a clock is the *process* that moves over one. So
  the rule falls out of which of the two is speaking. **The map stays
  append-only** — refusing to go backwards is right for a value, and `push`
  still refuses. **The gesture truncates**: `set_tempo` says *from here on*, so
  it drops whatever the map still held past `beats()` before writing. The past
  is untouched and stays convertible; what is discarded is an unplayed plan,
  which is what a live tempo change means.

  What makes that safe rather than destructive is the same distinction, spelled
  in the API: **adopting is authoring, forking is performing**.
  `clock.map = piece.map` reads the piece and edits it;
  `clock.map = piece.map.copy()` rehearses without rewriting it.

- ✅ **A tempo map is a value, and nothing said so** *(found 2026-09-01, with
  the user, working out who owns a piece's tempo — the question turned out to
  be malformed)*. The ownership question assumed the map is a *part* of
  something: a field of the document, or the clock's private state. It is
  neither. Three structures are fundamental here and `form` is one particular
  organization on top of them:

  | | what it is | kind |
  |---|---|---|
  | `TempoMap` | beats ↔ seconds | a value |
  | `Timeline` | beats → items | a value |
  | `TempoClock` | a position that advances | a process over both |

  A `Timeline` holds `(beat, item)` and knows nothing of tempo; a `TempoMap`
  holds tempo and knows nothing of items. They are **peers**, and nobody asks
  who owns a `Timeline`. What was actually missing were the two things every
  shared value in this system already has and the map did not: a way to be
  **shared** and a way to be **written down**.

  **Shipped, in both clients and all three bindings.** The map keeps a
  `version` (bumped by every write that lands) and serializes as its
  **breakpoints** — never its seconds, which are the cached integral `M(beats)`
  and would let a file assert a second its own tempi do not produce. Loading
  replays them through the ordinary writers, so a stored map that loads is one
  the client could have written and the door that reads a file is the door that
  checks it. `dump`/`load`, the one name every layer uses
  (`clausters_tempomap_dump`/`_load`);
  `CORE_ABI_VERSION` 31.

  And a clock **adopts** a map instead of copying it, which is what lets two
  clocks read one piece. The default is unchanged and unchanged on purpose:
  every clock builds its own, so the ordinary case passes nothing. What a
  shared map costs is one thing, and it is documented on the property: the
  driver recomputes every wait from the map on each pass, so an edit is *read*
  correctly with nothing to invalidate — but a clock asleep on a wait computed
  before an edit made through another holder only sees it on waking.
  `TempoClock.resync` is that call, and `map.version` is what it compares.

  What this made possible rather than what it broke: `TimeUnit::to_beats`
  stopped converting with a scalar (closed the same day, in the crate's plan),
  and the map still needs an **identity** — its own entry below, since a
  pending item filed inside a closed one reads as done.

- ✅ **A tempo map has no identity, so a save cannot name one** *(found
  2026-09-01, with the user, when the ownership question dissolved into this
  one)*. The map serializes (`dump`/`load`, its breakpoints) and it is shared
  by reference at run time, which is all a clock needs. What is missing is a
  way for a **stored** thing to say *which* map it is written against: an id
  and a table, the peer of `SourceId` and `sources` — the tree names material
  by id and a table says where it is; the tree places in beats and a table
  would say what a beat is.

  Two things fall out of it and are the reason it is worth doing rather than
  embedding a map wherever one is needed. **Sharing across a save**: two lanes
  written against one tempo stay one after a round trip instead of becoming two
  copies that drift. And **polytempo**: a canon at three tempi is three maps,
  each named — unrepresentable while a piece can only have "the" map.

  **Corrected and shipped** *(2026-09-01, by the user: "a Timeline needs a
  clock to run and a clock has a TimeMap; it should be possible to save the
  clock with its time map")*. The entry named the wrong object. A `Timeline`
  does not run by itself — it is played **on a clock** — and several timelines
  on one clock is the grouping that means something. So what an arrangement
  refers to is the **clock**, and a `TempoId` was a name for the wrong thing.

  What persists of a clock is exactly two things, which is what makes it a
  sane unit: its **name** and its **map**. Its position is transport, its queue
  is whatever happens to be scheduled, and its `timebase` is a choice of the
  *run* — pacing against the OS clock or a server's sample counter says nothing
  about the music, so a loaded clock takes this run's. `TempoClock.dump`/
  `load`, plus a `name` that follows the document node's own
  rule: it says what the clock is, never which one it is.

  Polytempo falls out and is tested: a canon at three tempi is three named
  clocks, not "the" tempo of a piece.

  **What is left is not this entry's**: the arrangement has to grow the
  reference itself — a lane naming the clock it runs on, and a table of them in
  whatever holds a saved piece. Where that table lives is the open "what the
  *second* document is" question in `crates/clausters-document/PLAN.md`, since
  `Session` holds `sources` today and `Session` is the arrangement's, while a
  score has a tempo too.

- ✅ **A tempo gesture can only be written at "now"** *(found 2026-08-31,
  writing the ten-clock example)*. `set_tempo` anchors at `beats()`, so a ramp
  asked for at beat 3 from inside a routine was written at 3.00034 — the
  real-time beat, not the routine's logical one. Inaudible, but a map that is
  going to be *saved as the piece's tempo* then has breakpoints off the grid.
  There is no way to say **where**: the map's own `push`/`shaped`/`env` take the
  beat, and the clock's verb does not pass one on. The missing thing is an
  argument — `set_tempo(..., at=beat)` — and **not** a second verb: `set_tempo`
  absorbed `ramp_tempo` precisely so there would be one. Both clients.

  **Fixed** *(2026-09-01)*, in both, and it turned out to be two things rather
  than one. The argument is there: `at=` / `{ at }`, in beats, which is also
  how a piece's tempo is written before any clock has run — and what the
  gesture *means* at an explicit beat was already settled by the truncating
  rule, so nothing had to be decided here.

  The other half is the default, and it is the one that fixes the 3.00034 the
  entry was actually about. With no `at`, a gesture made **from inside a
  routine on this clock** is now written at the routine's own logical beat —
  the yield-exact instant `Moment` already stamps on everything that wake emits
  — rather than at the paced `beats()`. So a tempo change written beside a note
  lands where the note is, which is the rule the rest of the client has always
  followed. Anywhere else (the main thread, another clock's routine) it is
  still `beats()`, which is what "now" means there. Measured in the test: at
  100 bps, `beats()` at that wake reads 3.0214 and the routine reads 3.

- ✅ **Three places call beats what is measured in seconds** *(found 2026-08-30
  by the user, from "concrete time is measured either in samples or in
  seconds; beats are an imposed abstraction")*. Beats are the `TempoClock`'s
  unit, and storing something in beats says *its seconds follow the tempo* —
  right for a note, wrong for anything whose seconds are already fixed. Three
  fixes, one finding to measure, and a prose pass:

  1. **`Automation` calls the seconds of an `Env` beats.** `Env` documents
     `times` as "the segment `times` **in seconds**"; `Automation.from_points`
     says "Times are **in beats**" and `duration()` says "The curve's length
     **in beats** (the sum of its segment times)" — and **nothing converts
     between them**: `points_to_env` stores the numbers as they arrive and
     `duration()` reads them back. One number with two names, working only
     because no conversion exists to be wrong. The curve is in seconds; the
     `Automation` side is what says it wrong.
  2. **A take's length is stored in beats.** `Vector.duration`,
     `Segments.duration` and `Segment.duration`, and `Vector.to_event` puts that
     number in the event's `dur`. A take's length is `frames / sample_rate`, so
     at double tempo the note is freed at half the wall-clock time over a buffer
     still playing at rate 1 — the take is cut. Durations of concrete material
     go in seconds.
  3. **`Segment` mixes the two bases in one tuple** — its own docstring says
     "``start`` is in frames, ``duration`` in beats"
     (`clausters/form/element.py`). One base for both fields.

  **The rule that decides each case** (the user's, and it is two rules): an
  **onset** is in the unit of what contains it — concrete material inside a
  sequence measured in beats is placed in beats; a **duration** is in the unit
  of the material — audio is seconds, a sequence of events is beats. Nothing
  that runs on a tempo clock changes: `Event.dur`/`delta`/`sustain`, a
  `Timeline`'s keys, patterns, routines, `Playhead`, and the editor's ruler and
  snap all stay in beats, and the conversion happens where the tree is flattened
  for playback (`form.render.to_timeline`), never in the structure — a timeline
  is ordered by one number and cannot hold two bases.

  **And the prose that follows the change**: the "in beats" lines of
  `form/element.py` and `form/aggregate.py` that stop being true, the crate's
  `Beats` alias and its doc lines, and wherever the books and
  `docs/architecture.md` explain the beats↔samples bridge. **Both clients**, and
  the format's half is `crates/clausters-document/PLAN.md` ("The document
  measures two kinds of leaf with one unit").

  **Fixed 2026-08-30, in one pass over the four packages.** The unit is
  **derived from what the element holds** and never stored: `duration_unit` on
  `Element` (`SECONDS` for `Vector`/`Segments` and for anything wrapped that
  measures itself in seconds — an `Automation`, whose times are an `Env`'s),
  `Body::duration_unit` in the crate, `Member.duration_unit` on a placement.
  The conversion moved to the **flattening** (`flatten(..., tempo=…)`, taken
  from the clock by `render`), the editor grew the **second ratio**
  (`units_per_second` beside `units_per_beat`, and `length_to_units` /
  `units_to_length` deciding which a number crosses on), the crate's `Place`
  stopped snapping a length that is not on the musical grid, `Mapping` carries
  `frames_per_second` beside `frames_per_beat` (`CORE_ABI_VERSION` 28), and the
  host draws a clip's `dur` through `clip_units`, which converts from the clip's
  own unit. `temporal_relation`/`relation` take a tempo, since an aggregate can
  now hold a lane of takes beside a lane of notes. Measured before the change,
  on a 96 000-frame take at 48 kHz: a `dur` of 2.0 sounded its two seconds at
  tempo 1 and was freed after **one** at tempo 2 — half the take.

- ✅ **A pass re-cued from the playhead drops the clip the playhead is
  inside** *(closed 2026-10-03 with `C54`; found 2026-09-07 by the user, by eye, in `editors/multitrack`:
  moving a clip **onto the playhead** while the piece plays makes it fall
  silent)*. `Playhead.play(at=...)` starts the scan at
  `Timeline.index_at(at)`, which is *the first item at or after that beat*, so
  an item that **spans** the cursor -- one that began earlier and is still
  sounding -- is not rendered at all. Every driver that re-cues live pays it:
  the multitrack example's `follow()` plays again from `transport.position` on
  each edit, which is what makes a mute or a drag take effect on the beat it is
  made, and a clip the line happens to be crossing disappears until the next
  pass reaches it from the front.

  A DAW starts such a clip **in the middle**: the piece is what sounds at a
  position, not what starts there. The seek primitive is right for what it says
  it does; what is missing is a second one beside it -- the items *live* at a
  beat, with how far into each the cursor already is -- and the decision of what
  a `Playhead` does with the answer, since an `Event` rendered from its middle
  is a shorter event at an offset the item itself has to know how to take.
  `Timeline.range` and `at` are the neighbours it would join.

  **It is both clients' at once**: `clausters.seq` is ported verbatim, so the
  web client's `Playhead` seeks the same way and the fix is one rule in two
  spellings.

  **Decided 2026-09-07 (the user), and it is wider than the seek.** The rule is
  not about re-cueing: *a playing timeline plays what is dropped on it, whether
  the material was put there before the line arrives or **while it is crossing
  that position***. Dropping a long take under a running cursor starts it
  sounding the moment it is released.

  From *where* is the whole of the answer, and it is two answers because the
  contents are two kinds of thing -- which is the distinction to write the code
  against, not "audio" and "MIDI":

  - **Continuous contents** (a take's samples) have a value at every instant, so
    a cursor that is a third of the way into the clip starts it **at the frame
    that corresponds** -- the piece is what sounds at a position, and a take
    entered from its middle sounds from its middle. Sample-accurate, from the
    release.
  - **Discrete contents** (events, notes) have values only *at* instants, so
    there is nothing at a moment between two of them. The pass starts at the
    **next** event, and one whose onset the line has already gone past is
    **not** recovered: *"the note-on ended up after the cursor passed and is
    not recovered"*. A held note is not resurrected by being dropped under
    the cursor, because the thing that would have started it already
    happened.

  That asymmetry is the design, not a shortcut: a sampled signal can be entered
  anywhere and an event cannot be half-triggered. It also says what the missing
  primitive answers -- the items **live** at a beat *and how far into each the
  cursor is* -- and what each item does with that offset: a take seeks, an
  event stream skips to its next onset.

  **What is still open** is where the rule lives. The seek primitive is one
  question (`Timeline.range`/`at` gain a neighbour); the *live* half is
  another, since a drop during playback is an edit reaching a running
  `Playhead` rather than a new pass, and today every driver re-cues by playing
  again from the transport's position. Both clients, one rule, two spellings.

  **The cursor is independent of the content, and that is the whole of it**
  *(the user, clarifying)*. A pass's position is a **time on the clock**: the
  content does not move it, and what sounds is whatever lies under it at each
  moment. Today it is an *index* -- `_feed` keeps `cursor: usize` into the
  entry list and walks it, sleeping to each onset -- and `Timeline.add` inserts
  with `bisect.insort`, so **an item added before the cursor shifts the list
  under a running pass and it replays the item it just played**. Nobody has
  reported that; it follows from reading the two together, and it is the same
  defect as the missed clip wearing different clothes: a position stored in
  terms of the content moves when the content does.

  **Reproduced 2026-09-08 by the user, by ear, and it is the pair of clauses
  above from one hand's one gesture**: in `editors/multitrack`, with the piece
  playing, drag a clip *while the line is just about to reach it* -- the picture
  ends up in one place and the sound stays in the other. The window is exactly
  that: a drag is reported **on release**, so for as long as the hand holds the
  clip the old pass runs the old list and plays the clip at the onset it no
  longer has; and the re-cue that follows starts at `index_at(position)`, so if
  the clip landed *behind* the line it is not rendered at all. Neither half is
  the host's -- the run's log carries every `"clip"` event with its new
  placement, and the picture was right throughout.

  So the fix is not a second seek primitive beside `index_at`. It is that a
  pass is located by time, and *what is live at this beat and how far into each*
  becomes a question that can be asked at any moment rather than a scan decided
  at the start -- **and that a clip under the hand is out of the piece while the
  hand holds it**, which is the half the reproduction adds: the host draws the
  drag live and reports it once, so a driver that only hears the release is a
  beat behind whatever it is playing.

  **This is now `C54`**, "A timeline plays what is under the cursor, and an edit
  reaches the pass that is running" -- the design above kept here as what was
  found, the milestone carrying the shape, the acceptance and the port. The host's side of the same rule -- one cursor, placed by a
  click, playing or stopped, and what a drop under it does -- is
  "One cursor, it is the transport's, and the content never moves it"
  (`crates/clausters-gui/PLAN.md`, Future directions), where the user's full
  specification is written down.

  **The audio half is verified, 2026-09-27, by the user, by ear** in
  `editors/edit_multitrack`: a clip dragged so the playing line lands inside it
  sounds at once from the frame the line is at, one dropped just ahead sounds
  when the line reaches it, and one dragged away from the line goes quiet --
  the server's transport doing it, as `O24` designed. What keeps this entry
  open is the events half, whose by-ear pass waits on `X3` (see `C54`).
  *(Closed 2026-10-03: the events half is the event lane's, keyed by the
  transport's position, so a note under the line starts at its next onset
  with nothing re-cued in a client; `C54` says why its timeline half had no
  case left.)*

- ✅ **Half the editors a hand can use have no history, because they edit
  through the raw event** *(found 2026-09-07 by the user, by eye, in
  `editors/pianoroll` and then `editors/bpf`: "ctrl+z / ctrl+shift+z does
  nothing", twice)*. Counted over the examples that let a hand edit a
  structure, it is four and four:

  | through `edit()`, with a history | through `on_event`, with none |
  |---|---|
  | `edit_curve`, `edit_notes`, `edit_samples`, `notation/score_editor` | `editors/bpf`, `editors/pianoroll`, `editors/pianoroll_midi`, `editors/multitrack` |

  The right-hand column subscribes to the widget and keeps its own list. Every
  gesture works -- the piano-roll's whole set does: move, resize, add, remove,
  marquee, quantize, cut, copy, paste -- and none of it is undoable, because the
  window's undo verb is addressed to the window and there is nobody behind it to
  answer. A sitting's trace over the roll carries 37 `notes` events, 6 `osc`
  events and **not one line of the editing seam**. `Ctrl`+`Z` in those four
  windows is a key that does nothing, silently, which is the same lesson a
  refusal nobody draws teaches.

  Two of them are the interesting ones. The **piano-roll** is presented as the
  editor-grade sibling of the multitrack's clip roll and is the roll a reader is
  likeliest to meet first, so the surface is met before the seam -- the opposite
  of the order the two were written in. The **multitrack** is the shape `O24`'s
  application takes, and it is the one whose edits already have somewhere to go.

  It is not a missing feature in the client: `edit_notes` drives the *same*
  widget through `edit()` and has the history, the domain and the refusals. What
  is open is whether these four are ported onto the seam, or whether a
  script-owned list is a legitimate second way to drive a view and the examples
  should say which one they are showing. **Related:** the piano-roll also loops
  with nothing moving -- `play` scans what is drawn and no `Playhead` is
  anchored to the line, the way `editors/multitrack` anchors its transport.

  **Re-read 2026-09-14**: `editors/multitrack` is `edit_multitrack` now, which
  edits through `edit()` and has the history, so the right-hand column is three:
  `bpf`, `pianoroll`, `pianoroll_midi`.

  **Re-read 2026-09-20**: `editors/bpf` is `edit_env` now, in both clients. What
  moved it was `Env` answering the curve protocol (`to_points`/`set_points`), so
  `edit(env)` opens the same `bpf` widget the example drove by hand -- and the
  file lost its script-owned break-point list, its `points_to_env` round trip
  and its `/gui_set` push along with it, because there is no second copy of the
  curve to keep aligned. `Ctrl`+`Z` works there now. **The right-hand column is
  two**: `pianoroll`, `pianoroll_midi` -- and they are the piano-roll twice,
  which makes what is left one question rather than three.

  **And that one question is not this entry's**, re-read 2026-09-21: the two
  survivors are the notes editor, whose seam `X3` exists to settle -- the events
  view is shaped out of the client's own objects, so what the crate edits is the
  first thing to decide and nothing under it can be ported before that. So what
  this entry found is closed on the client's side (`edit_curve`, `edit_notes`,
  `edit_samples`, `notation/score_editor`, `edit_multitrack`, `edit_env` all
  edit through `edit()` and walk one history), and the remainder is carried by
  **`X3 - The notes editor`** (`crates/clausters-apps/PLAN.md`), which already
  names this entry under its own "Related".

- ✅ **Assigning a running clock's tempo re-sloped the whole map from beat 0**
  *(found 2026-09-16 by the user, by ear, in an interactive session: a routine
  on `TempoClock(2)` with `t.tempo = 3` and later `t.tempo = 4`, heard as a
  hole and logged by the server as a run of `late bundle ... executing
  immediately`)*. The setter built `TempoMap.anchored(tempo, base)` from the
  last segment's start -- beat 0 on second 0 for a clock that never had a
  gesture -- so the second the clock was on now fell on a later beat: every
  queued beat in between was due at once, stamped in the past, and the
  breakpoints before the change were dropped with the old map. It was
  deliberate ("changes the slope without pinning the instant, which is what
  setting the grid does"), copied from `Editor.tempo`/`Transport.tempo`, where
  there is no playhead and replacing the map is a grid; on a clock that is
  playing it is a seek.

  **Fixed in both clients** by making `TempoClock.tempo` a reading only: the
  tempo sounding at the beat the clock is on. Assigning it raises
  (`AttributeError` / `TypeError`) and names `set_tempo`/`setTempo`, which
  writes the change at a place on the map. The affine cache that existed only
  for the setter went with it. The views' own `tempo` setters stay: whether a
  view should hold a map at all is the ownership entry above ("Nothing
  fundamental holds the tempo map").

- ✅ **"piece" names no structure, yet it names types, variables, a wire word
  and prose** *(found 2026-09-17 by the user, reviewing the tempo entry:
  "there is no structure defined that is 'the piece'", and on `PiecePlayback`:
  "the name should refer to the data structure")*. No structure is *the
  piece*: a `Timeline` need not be one and a `Multitrack` is a document. The
  word still stands for whichever structure a module happened to hold, some
  three thousand times across Rust, Python and TypeScript, so a reader has to
  work out each time which one it is. The rule is the one CLAUDE.md already
  states for "material": **name the structure**. What it reaches, and it is
  general, not one rename:

  - **Types named for no structure.** `PiecePlayback` (`clausters-editing`)
    plays a `Multitrack` document on the server -- `sync`, the transport verbs,
    the meters -- and becomes `MultitrackPlayback`, beside `MultitrackEditor`
    and `MultitrackDomain`. `PiecePosition` (`server::clock_axis`) is the
    transport's position in samples, a quantity of the transport and not of any
    structure, and becomes `TransportPosition` -- beside `TransportSample`, the
    transport's clock, so the pair reads as clock and position, and matching
    the `TransportPos` UGen and `positionSample` on the wire. The test doubles
    `PieceServer`/`PieceHost` follow what they fake. **Renamed 2026-09-17**:
    `MultitrackPlayback` (its wasm class too; the C symbols never carried the
    word), `TransportPosition`, and the doubles `TransportServer` (a server
    that answers for its transport) and `HeadClockHost` (a host that records
    `head_clock`). Variables holding them, the wire word and the prose still
    say "piece".
  - **A wire word.** `"piece"` in `/gui_headClock`, `--clock piece` and
    `Transport(head_clock="piece")` means "draw from the transport's position";
    it is protocol, so its rename goes through `docs/gui-protocol.md`, the host
    and both clients together.
  - **Variables and parameters.** `piece`, `piece_widget`, `piece_len`,
    `send_piece`, `render_piece` and the rest, most of them holding a
    `Multitrack`: named for what they hold.
  - **Prose.** The books, `docs/schemas.md` ("where the piece is") and
    CLAUDE.md, which names the work "the composition" / "the piece" and so
    licenses the word. What the work is called, if anything, is decided there
    first, since every other rename follows it. **Decided 2026-09-17 (Phase
    7): nothing** -- the word is retired and the prose names the structure
    (decision 14 of the tempo entry, and CLAUDE.md's vocabulary section).

  A rename is not a search-and-replace (CLAUDE.md): each sentence it touches is
  re-read for which structure it means.

  **Closed 2026-09-17 (Phase 7), in every package.** The wire word is
  `"transport"` in `/gui_headClock`, `--clock transport` and
  `head_clock="transport"`, since what it selects is the transport's position;
  the editing request and outcome key `piece` is `multitrack`, the mixer's
  graph is `clausters.multitrack.N`, the transport row's controls are
  `transport_*`, and the recorded vectors are regenerated with them. Beyond the
  types already renamed: `edit::Piece` is `MultitrackEdit`, `instance::PIECE`
  is `MULTITRACK`, the host's `document/piece.rs` is `document/multitrack.rs`
  and the description it draws is `tree::Picture`. The prose names the
  structure everywhere a reader types against it; the record (the build log,
  this plan set, the existing `docs/decisions.md` entries) keeps the old word,
  and a new decisions entry says why. Plain English survives -- one piece of
  code, a file written in two pieces.

  **What the rename missed, found 2026-09-18** while closing the tempo entry:
  the pass searched the word standing alone, so every name carrying it inside
  (`tick_piece_clock`, `beats_to_piece_samples`, `_piece_secs`, `render_piece`,
  `PIECE_BEATS`, `endOfPiece` in the web book, and some fifty test names and
  helpers) kept it. They are renamed for the structure each one holds.

  **And "the composition" was never reached**, though decision 14 retired it
  with "the piece": some hundred and fifty sentences across the crates, both
  clients, both books and `docs/` still named the work that way. Each is
  re-read for the structure it means -- the document, the multitrack, `form`'s
  tree, or the data an editor edits, whose overtaken-edit reason is now "the
  data changed since this edit" -- and the uses that mean something else (a
  layout's composition of sizes, an input method's, Faust's composition
  operators, a window of widgets) stay.

- ✅ **A catalogue view whose facts do not read is drawn as a bare widget, and
  says nothing** *(found 2026-09-17 by the user: "notes shows nothing", on
  `editors/edit_notes`)*. The roll's marker lane is `time label` pairs, and the
  crate's `Roll` typed it as numbers, so a timeline holding one `OscItem` failed
  to deserialize and `catalogue::props` answered `None`. Both clients turn that
  `None` into `{}` (`_native.view_props`, the page's `viewProps(...) || "{}"`),
  and `View.catalogue` stamps an id on it: a `pianoroll` with no notes, no ruler
  and no map, on screen, with nothing in any log. The lane's type is fixed; the
  silence is not, so the next fact a caller gets wrong fails the same way.
  `None` means two things there -- a kind the crate does not draw, and facts
  that will not read -- and neither should become a widget. The door should
  answer with the reason (serde's error names the field), and both clients
  should refuse the build with it, in one commit.

  **Fixed 2026-09-17, the same day.** `catalogue::props` answers `Result`,
  the FFI and the wasm doors carry the reason as `{"error": reason}` (core ABI
  v68), and `_native.view_props` and the page's `View.catalogue` raise it.

- ✅ **A frozen clock keeps waking its routines, so the resume bursts and then
  falls silent** *(found 2026-09-18 by the user, on `transport/freeze`: "on
  resuming it runs several events together, then a silence, and goes on with
  the rest")*. `TempoClock.freeze` held the beat that `beats` reports, but the
  real-time driver never read it: `_run_rt` (the page's `pump`) kept measuring
  each queued beat against the unshifted origin and woke it on time. The three
  seconds of events went out stamped into the server's frozen queue, which
  released them together on `transport_play`; `thaw` then moved the origin
  forward by the pause, so the next wake waited as long again. `thaw` also left
  the wall-clock origin behind, so a clock stamping NTP timetags came out of a
  pause early by its length.

  **Fixed 2026-09-18, the same day, in both clients.** The driver wakes nothing
  while the clock is frozen (the page's `freeze` also cancels the armed wake),
  `thaw` shifts both origins by the pause and wakes the driver, and a test in
  each client holds a routine through a freeze and checks it resumes a beat
  apart.

- ✅ **A clock read from inside its own routine answers the physical beat**
  *(found 2026-09-16 by the tempo audit, filed on its own 2026-09-18 when that
  entry closed)*. `TempoClock.beats()` and `TempoClock.tempo` read the paced
  now, even from a routine the clock is waking, so a routine that yields to
  beat 0.999 and reads the clock sees wherever physical time has got to --
  verified: 1.80 beats and a tempo of 4.0, the one written at beat 1, where
  the routine's logical beat is still 0.999. `set_tempo` already takes the
  routine's logical beat (`_gesture_at`), so the write and the read disagree
  about where "now" is. SuperCollider answers the logical time inside a
  routine. Both clients behave alike today.
  **The decision:** whether `beats()` and `tempo` answer the routine's logical
  beat when read from a routine on that clock (sclang's rule), or whether that
  reading is a separate verb and `beats()` stays physical everywhere.

  **Decided and fixed 2026-09-18, in both clients: sclang's rule.** Read from
  a routine the clock is waking, `beats()` and `tempo` answer that routine's
  logical beat; anywhere else, the paced beat. The routine is the ambient one
  (`main.current_routine`, `currentRoutine()`) and its `clock` is the one
  asked -- the test `locate`, `Moment` and a timeline's child view already made.
  `set_tempo` lost its own copy of the rule, since `beats()` now says it. What
  reads `beats()` from a routine follows: `sched` counts from the logical beat
  (a late wake no longer pushes what it schedules later by its lateness), and
  so do `bar`, `beat_in_bar`, `quant` and the beat `stop` holds. `locate` is
  unchanged -- it never read `beats()` -- and still puts the beat on the
  physical now. No physical reading for a routine was added; nothing needs one.

- ✅ **The book's examples import names that no longer exist, and nothing
  reads a book's code** *(found 2026-09-21, reviewing the tree)*. Three, each a rename the prose did not follow:
  `docs/src/composition.md`, "Editing a multitrack", imports `Arrangement` from
  `clausters.multitrack` and `ARRANGEMENT` from `clausters.document` — the type
  is `Multitrack` since 2026-09-08 and the vocabulary is `MULTITRACK`; and
  `docs/src/gui/model.md`, "The four containers", imports `field` from
  `clausters.gui` and gives it a row of the table, a builder removed with
  `b75a4298` ("track and clip stop being widgets"). The module docstring of
  `clausters/gui/guidef.py` still names `field` among the containers too.
  The web book carries the same snippet (`clients/web/PLAN.md`, "Found by
  use", "The web book and README name a surface the package does not
  export").
  **What it exposed:** nothing reads the code in a book. pyright reads the
  examples and the tests, and the doc build reads links, so a snippet that no
  longer imports compiles, tests and builds clean. A script that imports each
  name of every `from clausters... import` in `docs/src` found all three in
  under a second, and the web book's `import { ... } from "clausters"` checked
  against the built package found its two. **To do:** fix the three, and make
  that check a test in each client's suite, so the next rename fails there.

  **Fixed 2026-09-21.** `composition.md` edits through `MULTITRACK` and reads
  back with `Multitrack.read`, and its list says the **multitrack** is the
  tracks plus what there is one of, where it still said the arrangement. The
  GUI chapter's "four containers" say what a `field` is now — the
  free-standing ruler, written by `timeruler` or `node("field", ...)` — and
  its worked window puts a take, a curve and a ruler on one axis instead of
  lanes made of fields; `gui.md` names `timeruler` where it named `field` and
  `track` as builders, and says the multitrack is one widget. The docstrings
  that listed `track`, `clip` and `field` as builders (`clausters.gui`,
  `guidef`, `timeruler`, the gesture and theme notes) name what exists, in
  both clients, and `docs/gui-protocol.md` no longer says a `field` states a
  clip's placement. `tests/test_book_imports.py` resolves every
  `from clausters... import` in the Python book, the server book and the
  README — 375 names, and the four this entry found fail it on the old pages.
  What it does not read (a snippet's calls) stays by eye; the one snippet that
  changed was run end to end.

- ✅ **The wheel's `clausters-gui` cannot open a standalone window or sound a
  session** *(found 2026-09-21, the same review)*. `build_native.py` builds the
  host with no extra features unless `CLAUSTERS_GUI_FEATURES` says otherwise,
  and neither `release.yml` nor `setup.py` sets it, so the wheel carries a host
  without `standalone`. Run from the staged `_bin`, `clausters-gui
  --standalone <name>` exits with "this clausters-gui was built without
  standalone support; rebuild with `--features standalone`", and `--session`
  opens with its takes drawn empty and nothing to play them. Yet the package's
  `README.md` lists `clausters-gui --standalone` among what `pip install`
  gives, `docs/src/bundles.md` and `docs/src/configuration/gui.md` present it
  as the launch, and `docs/architecture.md` names `clausters-gui --session` as
  the multitrack editor's entry point. Driven from a script (`Session.gui()`) nothing is missing: the
  host is a client there and the server is the script's.
  **The decision:** whether the wheel's host links the embedded server —
  `standalone` (the `synth` family only) or `standalone-faust`, which also
  links libfaust from a binary built in the `crates/clausters-gui` workspace, whose
  rpath has to find `_libs` the way the root crate's `build.rs` makes the
  server's do — and what that weighs against the 15 MB host staged today; or
  whether the wheel stays a client's host and the docs say a standalone host
  is a source build. Either way the docs and the wheel say the same thing.

  **Decided by the user 2026-09-22 and done: the host ships as the standalone
  application.** `build_native._gui_features` builds it with `standalone-faust`,
  degrading to `standalone` where there is no libfaust to link, the way the
  server degrades to a SynthDef-only build -- and a release cannot degrade,
  since `CLAUSTERS_REQUIRE_COMPLETE` refuses the skip that would.

  **What it needed first was an rpath.** The server crate's build script emits
  `-l faust` and its search path, and those reach a binary that depends on the
  crate; the *rpath* does not, because a link argument is the linking package's
  and stops there. So the host came out with `NEEDED libfaust.so.2` and no
  `RPATH` at all -- `ldd` answered "not found" even on a machine with libfaust
  installed. `crates/clausters-gui/build.rs` states the same recipe the root one does,
  under the feature that links it. Measured on the staged tree, copied away
  from the checkout with `HOME` pointing nowhere: 18.2 MB (was 14.5), libfaust
  resolved through `_libs/`, and `--standalone` looking for the GuiDef instead
  of refusing the mode.

  `scripts/refresh-bin.sh` stopped forcing `standalone` -- it did so because
  the wheel left the mode out, and now that would be the one thing making a
  manual test differ from the package. `BUILD.md`'s artifact table and
  `docs/contributing.md` say what the wheel's host is.

- ✅ **"Lane" has a fifth sense in the host: a horizontal band of a
  drawing** *(found 2026-10-01, renaming the multitrack widget's row to
  `TrackRow` in `C57.0`)*. Beside the four structures `C57.0` names, the host
  calls any horizontal strip of a view a lane: the theme's `lane` and
  `lane_alt` roles (a background a track and a roll's grid share), the
  `waveform`'s and the `plot`'s channel rows ("multichannel lanes", the
  waveform's `LANE` rect), the analysis lanes a `spectrogram` counts for a
  y gesture, `host/bands.rs`'s "a pitch row and a lane", and the roll's
  velocity strip. None of them is a structure, so `C57.0` left them; a theme
  role is a name on the wire (`theme={"lane": ...}`) and moves with any
  rename. Open: whether the drawing word stays "lane" — the DAW's word for a
  strip, as in "automation lane" — or every band is named for what it shows.
  *(Decided 2026-10-03 with the user: it stays. Reading the host found more
  than this entry listed -- a signal view's row, which may hold several
  channels overlaid, a whole view stacked on a shared time axis, and a roll's
  curve rows -- all drawing, none a structure, and "lane" is the field's word
  for a strip. A rename would be some 380 internal names and a theme role on
  the wire for no reader's gain. What was wrong is fixed: the two theme roles'
  comments named a track's lane and a velocity lane, neither of which paints
  with them.)*

- ✅ **The composition chapter's "Mixing is the multitrack's" describes the
  tree that was walked off** *(found 2026-10-01, renaming take lanes in
  `C57.0`)*. `clients/python/docs/src/composition.md` says every *element*
  carries `mute`, `solo` and `level`, inherited down an aggregate, and shows
  `bass_track.mute = True` / `lead_track.level = 0.5` over names nothing
  defines — the general tree's mixing, from before the multitrack held its
  own (`Track.muted`, `Track.soloed`, its strip). The web chapter has no such
  section, so the two books also disagree. The section is to be rewritten
  over the multitrack's own mixing, in both books, or removed.
  *(Fixed 2026-10-01: both books say a track's `muted`, `soloed` and
  `level`, and the rule `multitrack/nodes.rs` applies. The web chapter did
  have the section, with the same tree and `bassLane` names, so what was
  stale was one section in two books.)*

- ✅ **Two rolls on the shared transport: one roll's line follows the other's
  sequence, and two sequences cannot sound together from a script**
  *(found 2026-10-02 by the user, trying `C58` by hand with two rolls, `a`
  and `b`)*. Every `play(sequence)` and every notes editor plays on one
  transport, the notes editor's (`NOTES_EDITOR_TRANSPORT`, 3), as decided for
  `C58`. Two things follow.
  - **The line is the transport's, not the sequence's.** A roll draws its play
    and position line from that transport (`head_clock`), so with `b` loaded
    and `a`'s window open, `a` is silent and its line still moves with
    `b`'s `play`, `locate` and `stop`: a window showing a position that is
    not its own. With the shared transport kept, the fix is that a roll
    follows the transport only while the lane holds its sequence, and rests
    at its own position cursor otherwise, following again when its sequence
    plays — in the shared playback and the notes editor, both clients.
  - **`t = play(a); u = play(b)` does not play both**: the second displaces
    the first, and `t` and `u` are one object. What sounds two sequences
    together today is a copy that joins them (`EventSequence([(e.at,
    e.event) for e in a.events] + ...)`), which no longer follows the edits
    of either, or a multitrack with each sequence the source of a region on
    its own track, which plays them on the multitrack's transport and keeps
    each roll editing its sequence. If two sequences together is the
    ordinary case from a script, it needs **a transport per sequence**, which
    also ends the first problem, since each roll follows its sequence's.
  - **What a transport per `play` would take.** The server does not create
    transports: they are fixed slots, `--transports` (8 by default), capped
    at 64 by the shared-memory table (`MAX_TRANSPORTS`). So it means handing
    out a free slot. Of the 8, four are taken (0 the multitrack, 1 the audio
    editor, 2 the host's monitor, 3 the notes editor), leaving four for
    sequences at once unless `--transports` is raised; when none is free,
    `play` either fails or displaces another, and which is to be decided. It
    needs an id space for transports in `IdSpaces`, the fixed ones reserved
    and shared between clients as node ids are; a playback per transport
    rather than per server (its following group, its governed group, its
    lane), with the `NOTES_EDITOR_TRANSPORT` constant gone and each roll
    following its sequence's transport; and a rule for giving the slot back
    — a sequence keeps its transport while it is loaded, and an explicit
    `t.free()` or the session's close returns it, rather than the garbage
    collector. The server itself does not change, neither protocol nor ABI,
    unless more than 64 were wanted.
  - Open: whether the shared transport stays with the first fix, or
    `play(sequence)` takes a transport of its own.
  *(Fixed 2026-10-03, by the second: the user asked for "a transport per
  play, and ids; with no transports left it fails, saying to raise
  `--transports`".)*
  - **Transports are a space of the ids.** `clausters_core::ids::IdSpaces`
    has a fifth space, `Space::Transports`, sized from the server's
    `--transports` (`ServerShape::transports`, entry 15 of
    `/server_query.reply`) and sliced by a client's share like the other
    four, so a script and a GUI host on one server never take the same one.
    Running out is `IdError::Exhausted(Space::Transports)`, whose message
    names the flag.
  - **A playback takes its transport, and gives it back.** The crate's
    `NotesPlayback` holds none until its `open` verb or its first play, and
    its `close` releases it; `NOTES_EDITOR_TRANSPORT` is gone. Each client
    keeps one playback **per sequence** on a server rather than one per
    server, so `play(a)` and `play(b)` answer two `Transport` objects and
    sound together, playing a sequence again answers the transport it has,
    and a roll's play cursor is its own sequence's -- every roll over one
    sequence shares that one. The host does the same for the rolls it opens
    over a session's sequences.
  - **Who gives it back.** `Transport.free` (new, both clients): the sequence
    stops, its lane and groups are freed, and the transport returns to the
    space. A roll gives its sequence's back when the last roll over it
    closes, unless a script was handed the transport (`play(sequence)`, a
    roll's `transport`), whose it then is. Closing the server's handle
    forgets them and tells the server nothing, as for any node it made.
  - **No number is reserved for an application.** The user then asked
    whether, with the ids in place, each application still needed a
    transport of its own by number, as they had (0 the multitrack, 1 the
    audio editor, 2 the host's monitor, 3 the notes editor). It does not:
    those numbers existed because nothing allocated, and 1 and 2 were two
    numbers for one crate playback held by two endpoints. The audio editor's
    playback and the host's monitor now take theirs as a sequence does, and
    `AUDIO_EDITOR_TRANSPORT` and `MONITOR_TRANSPORT` are gone. **Transport 0
    alone stays addressed by number** (`FIXED_TRANSPORTS` is 1): it is what a
    server's own transport methods and a command with no playback behind it
    address, and a multitrack plays on it.
  - **So a script takes one too**: with nothing reserved, a number above 0
    picked by hand may be somebody's, and `server.transport_new()`
    (`transportNew`) takes a free one for a timeline or a group of the
    script's own; `transport_at(n)` addresses one already known.
  - **The default went from 8 to 16** *(the user, the same day, on being
    told what 8 left: seven above 0, and three for a script beside a GUI
    host)*. Fifteen are above 0, so a script alone plays fifteen things at
    once and a script with a GUI host seven (the host takes eight).

- ✅ **A loop asked while stopped was lost, and a script's loop was not the
  roll's** *(found 2026-10-02 by the user, trying `C58` by hand:
  `t.loop(0, 2)` did nothing)*. The crate's loop verb applies only to a
  rolling pass and nothing kept it, and a short pass had already ended on its
  contents. And the roll's loop is a selection plus a switch — Alt+drag a
  time range, then `L` — which the script's call never touched, so a window
  open on the sequence showed nothing of it. The user asked for the API to
  follow the GUI's actions, and named the two selections apart.
  *(Fixed 2026-10-02: the transport keeps a `span` and a loop switch as
  state, kept stopped and read by the next play, and with a sequence loaded
  they are its rolls' — a span set from the script is drawn as the band a
  sweep leaves, a range swept there reads as the span, and `L` is the same
  switch: `t.loop(0, 2)`, `t.unloop()`, `t.span`, `t.looping`. The events a
  hand marked are the window's: `roll.selected` (a query of the host's new
  `selected` prop, by note id), `roll.select(events)` and `roll.unselect()`.
  `seq.events.range` became `between`, off Python's `range` — and went
  back to `range` once the editors no longer used the word (2026-10-02, the
  user: it is the more correct word, and a method does not shadow the
  builtin). The editors' hook `selected()` became `selection_moved()` to
  free the name.)*

- ✅ **The points editor still says `selection`** *(found 2026-10-02
  closing `C61`)*. The three applications read what the hand marked as
  `selected`, in the structure's own type, and the time range as their
  transport's `span`. `PointsEditor` is not an application yet, and it still
  keeps the swept range as the `editor.selection` dict (`start`, `len`, a
  `value` band). It was the base class `Editor`'s, so every application
  carried an `editor.selection` that stayed `{}`; the same day the field and
  the sweep handling moved down into `PointsEditor` in both clients, and the
  hook it fed (`selection_moved()` / `adopt_selection()`, overridden
  nowhere) went. What is left goes with `X4` in
  `crates/clausters-apps/PLAN.md`, which says what replaces it.
  *(Fixed 2026-10-02 with `X4`: the points editor is the crate's application,
  and the dict is its `span` -- the time range, its own since a curve has no
  transport -- and `selected`, the points the sweep covers.)*

- ✅ **A channel list cannot be laid on a control's bus** *(found
  2026-10-06, giving the built-in `default` its `out` control;
  `crates/clausters-apps/PLAN.md`, "A track's gain automation does not reach
  its notes")*. `out(bus, [left, right])` lays the channels on `bus`,
  `bus + 1`, ... and refuses a `bus` that is not a number (`_out_channels`,
  and `outChannels` in `clients/web/src/defs/ugens/io.ts`): "a signal bus
  cannot be offset per channel client-side". So an instrument with an `out`
  control -- what a note needs to sound into a track, and the convention an
  event's `out` key assumes -- writes each side by hand
  (`out(bus, left), out(bus + 1.0, right)`), as the twins of `default` now
  do. The refusal predates the server reading `control + constant` as a
  static bus index (`docs/auto-order.md`); with that, a channel list on a
  control can be `Add(bus, i)` per channel and stay sortable. Both clients,
  in one change, with `replace_out` and `out_ctl`.
  *(Fixed 2026-10-07: a writer given a channel list and a bus that is a
  node writes the first channel on the node itself and each one after on
  `Add(bus, i)`, in `out`, `replace_out` and `out_ctl` of both clients; a
  constant bus is offset as before, and the only bus still refused is a
  list of them. The twins of `default` are back to
  `out(bus, pan2(sig, pan))` and still serialize to the built-in's spec,
  and one parity vector holds the two clients to the same def.)*

- ✅ **The multitrack session's views, read and written by hand.** Found
  2026-11-28 while closing `C77`: a multitrack session carries how each
  window looked at it (`MultitrackView`, `TrackView`, `TakeLaneView`), and
  that shape is declared in `clausters_apps::multitrack::view` and read and
  written again, with the defaults an omitted field takes, by
  `clausters.gui.editing.multitrack_view` and the web client's
  `gui/editing/multitrack-view.ts`: the same three copies `C77` removed from
  the document's types. The fix is `C77`'s, a door over the crate's types,
  beside them in `clausters-apps` since the document crate cannot name them.
  *(Fixed 2026-11-28, in two commits. One difference went first, as its
  own fix: a session's dangling sources, which the crate reads off its
  regions and its general tree and both clients off the regions alone, are
  now the crate's. Then `clausters_apps::values`, the door both clients
  already read the document's values through, answers the session's three
  views and where a pass over it ends (`end`), read whole and written as
  the crate writes them; the views' skip predicates are
  `clausters_document::value`'s, made public for it. Both clients' view
  classes keep their fields and default none.)*

- ✅ **Modules of the shared core with one user and no reason written**
  *(found 2026-11-29, the same reading)*. The core is where a rule more
  than one crate or client reads is written once, and eight modules have
  one reader: `event_bus` and `pvprog` the server, `edit` none at all (its
  last caller, the server's buffer edits, is gone), `oscil`, `time` and
  `workspace` the host, `event_graph` the editing crate, `channel_matrix`
  and `spectrum` other modules of the core. Each moves to the crate that
  reads it, or says why it stays.
  *Fixed 2026-11-29.* Read again with every use counted (a grouped
  import, a re-export, a doc comment set aside), ten modules had one
  reader or none. What moved, unchanged but for the paths it names:
  - `edit` had none: its last caller, the server's buffer edits, went
    with 0511c1cf9 on 2026-10-29. It is gone, with its tests.
  - `event_bus` and `pvprog` are the server's (`dsp::event_bus`, beside
    the buses, and `dsp::pvprog`); the clients write the events' JSON and
    the bin programs by name and read neither. The decision that placed
    the evaluator in the core says where it is now.
  - `oscil` and `workspace` are the host's (`host::graphics::oscil`,
    `host::workspace`); `oscil`'s reason for the core was a client drawing
    its own trace.
  What stays, and why, written in each module where it is not plain:
  `event_graph`, since the server's lane tests build the graphs they
  play and the server sits below the editing crate; `time`, since its
  decision puts the ticks inside the applications too; `channel_matrix`,
  `spectrum`, `audio_editor` and `bytes`, read by other modules of the
  core (the segments, regions and mixer; the transform; the mixer; the
  caches and the OSC score).

- ✅ **The shared core is 56 modules side by side** *(found 2026-11-29,
  the same reading)*. A numeric operator, the shared segment's layout, a
  sound file's header, the multitrack's node system and the widget ids sit
  at one level, so what the crate holds is read off a list rather than off
  its shape. Grouped by what each module is, with every path that names
  one moved in the same change.
  *Fixed 2026-11-29.* The 50 modules left after the ones with one
  reader moved are ten groups, each a module whose page lists its own:
  `math` (the operators, the numeric functions, the generator, ratios,
  warps, envelope shapes), `dsp` (the FFT, the windows, resampling, the
  denormals policy, the channel matrix), `analysis` (peaks, the
  transform, spectral summaries, the spectrum, loudness, the stereo
  measurements, the frequency scales), `timing` (a time, the tempo map,
  the clock's arithmetic, clock sync, a transport's pass, a timeline's
  plan), `wire` (OSC, the replies, MIDI, the two shared-memory layouts,
  the id spaces and widget ids), `formats` (sound files, the bundle, the
  configuration, the caches' bytes), `platform` (files, folders,
  records, threads), `events` (an event's keys, a lane, the notes'
  graphs), `graphs` (the editors' node systems, a node's editor, the
  patcher's pass, a plugin def's recipe) and `takes` (a region's and a
  segment's arithmetic). The code moved unchanged; every path that
  names a module (the crates, their tests, the bindings, the comments of
  both clients, the books, the decisions, the skills) moved in the same
  commit, and the C ABI's header was generated again (one constant
  changed place). The plans' records keep the paths they were written
  with. The default and GUI test rows, the plugin host, clippy, rustdoc
  and the wasm gate pass.

- ✅ **The shared core's own description is stale** *(found 2026-11-29,
  reading the crate as a whole)*. `clausters-core`'s crate documentation
  lists 30 of its 56 modules (none of `replies`, `timeline`, `pcm`, `midi`,
  `mixer`, `folders`, `records`, which the one-implementation track put
  there), still says JavaScript comes later, and its manifest's
  description names only the builtins, the generator and the timing and
  OSC math; `oscil` gives as its reason a client drawing its own trace,
  which the clients never do.
  *Fixed 2026-11-29*, after the core's modules were grouped. The crate's
  page says what the core is (every rule more than one crate or client
  reads, linked as Rust and bound through the C ABI and wasm), what the
  audio thread may call and what is native only, and lists the ten
  groups, each group's page listing its modules; the manifest's
  description names the same groups. `oscil`'s claim went with it to the
  host. The `clausters-gui` skill's table named a `bytes` module of the
  host's crate root that is the core's (`formats::bytes`); the row is
  gone.

- ✅ The FFI-overhead threshold at which the scalar builtin uses a pure-language fallback instead of crossing the boundary.
  *Answered 2026-11-29: there is no threshold, and no fallback at any
  size.* A builtin computed in Python would be a second implementation
  of a rule the core holds, which the standing rule forbids ("The logic
  is in Rust, and there is one of it", `AGENTS.md`), and it would not even
  be the same number: Python's `float` is `f64` and the server computes
  the operators in `f32`, so a fallback below some size would answer one
  value for a scalar and another for the same input inside a list. The
  client already crosses once per call whatever it holds
  (`_native.unary` and its siblings hand the core a flat slice, a scalar
  being a slice of one), and the web client calls the core through wasm
  the same way, with no local formula. Should one crossing per scalar
  ever be measured too slow, the answer is a cheaper crossing (more
  values per call), never the rule written again.

- ✅ **`pwrand` with no weights always gives the first item** *(minor)*. Found
  on 2026-12-26 by the walk over both clients. `weights` has a default that
  weighs nothing, so `pwrand([1, 2, 3])` is `1, 1, 1, ...`; the web client asks
  for the weights. It is required, or its default weighs all alike, in both.
  **Fixed (2026-12-26):** none given weighs all alike, in both clients.

- ✅ Acceptable equivalence level for higher math vs Faust (a concrete
  tolerance).
  **Fixed (2026-12-27):** 4 units in the last place of a float32, about 5e-7
  of the value, measured over the range a signal has each op in: `sin`, `cos`,
  `tan`, their inverses, `exp`, `exp10`, the logarithms, `sqrt`, the roundings,
  `min`, `max`, `atan2` and `pow` are the same bits in both families, but for
  a `pow` with a constant exponent, which LLVM takes apart and is 3 away. The
  contract is in the plan's "Numeric equivalence", and
  `the_higher_maths_agree_with_the_cores` holds it.

- ✅ Whether a separate `cdylib` for `clausters-ffi` is preferable, or exposing its C-ABI from the same `libclausters` (initial preference: separate, so as not to couple client and server embed).
  **Fixed (2026-12-27):** it is separate, and has been since the crate was
  made: `libclausters_ffi` is the client's core and `libclausters` the server
  in the process, each loaded on its own, and nothing came to want them as
  one.

- ✅ **The packaged host and code editor have no plugins** *(2026-12-27,
  exploring the multitrack's plugins)*. The wheel's server was built with
  `plugin-clap,plugin-vst3` on Linux and brought `clausters-plugin-host`; its
  `clausters-gui` was built with what `_gui_features` (`build_native.py`) said,
  which named neither, and `clausters-editor` was built without them too. So
  the applications opened from an install, whose engine is the one in their own
  process, listed no plugin, and the manual's "Effects" described them with no
  word of it.
  **Fixed (2026-12-27):** what is packaged always has plugins, in every binary
  with an engine in it, though a plain `cargo build` leaves them out. Which
  features those are, and the helper beside a binary, are `build_native.py`'s
  (`plugin_features`, `stage_plugin_helper`), and the code editor's wheel takes
  them from there; `install.sh` builds the same. The editor's third-party
  notices cover the plugin crates and the helper's. Linux is the one platform
  where a plugin can be hosted so far.

- ✅ **What a server sounds recorded with one verb** *(asked by the user,
  2027-01-01)*. Recording was a node (`play(disk_out(sig, path=...))` writes a
  signal to a file the caller names) and nothing prepared one for what the
  outputs already sound.
  **Done (2027-01-01):** `prepare_for_record`, `record`, `pause_recording` and
  `stop_recording` on the server of both clients. The node is at the head and
  reads each output through a new UGen, `InPrevious`, the last block whole:
  at the tail it would have missed every synth made after it, the tail being
  where a new one goes. With no path the file is named by the local time, from
  the core's `file_stamp`, in the current folder. It follows no transport, and
  is not meant to: it records in real time what the server sounds, rolling or
  not, where `/midi_record` and an armed track keep what comes in while a
  transport rolls.
