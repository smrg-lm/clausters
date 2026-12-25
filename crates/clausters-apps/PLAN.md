# clausters-apps — the applications over the document

The roadmap of `crates/clausters-apps`: the applications, each written once in
Rust, run by the standalone GUI host and bound by every client. A roadmap plus a
checkbox per milestone; the order in which they are taken is `ROADMAP.md`'s, and
a milestone's number is not an order.

## What the crate is

The rules are the crate's own (`src/lib.rs`): an application **draws nothing**.
It answers a window as a GuiDef and a correction as props, and reads the gestures
the host reports back — the same protocol every client speaks, which is what lets
one application run in a Python script, in a page and in `clausters-gui --session`
without knowing which. It never depends on the host and the host's renderer never
depends on it. The facts of a running system (widget ids, buffers, buses) are the
caller's and come in as arguments.

Under it: `clausters-document` holds the model, `clausters-editing` the
projections a structure owes its endpoints (props, payloads, the instance, the
applier). What is here is the application: the composition, the controls beside
the structure, and the answer to each gesture.

**The undo order is the crate's too.** `editing::Editing` holds one history and
seats every editor as a member (`Member::{Multitrack, Audio, Notes, Points,
Score, External}`), so two applications composed in one context walk one order
and one opened alone is a context of one. A structure the crate does not apply
joins as an external member and gets its legs back.

**One `edit` for every application** *(the user, 2026-10-05, planning `X5`:
the `edit` API has to stay consistent across all the applications)*. Each
application is reached through the same verb with the same contract, and an
application that needs to depart from it changes the contract for all of them
or does not depart:

- `edit(structure, *, sample_rate, host, open, **options)` in Python and
  `edit(structure, options)` in TypeScript, the editor chosen by **what the
  structure holds**, never by the class that built it.
- It **returns the editor**, open unless `open` is false: the handle the window
  is addressed by (`close`, `on_closed`, `undo`/`redo`). Never the data.
- **The edited data is read on the structure passed in**, which is the edited
  one. The two exceptions are stated in `edit`'s own docstring and are part of
  the contract: a sound file, which the audio editor writes only on `save`
  (its `file` reads what it is now), and a timeline, which is code and is
  rendered first, its events being the editor's `sequence`. A server buffer
  opens in no editor since `X34`.
- **The options common to every editor** (`title`, `width`, `height`,
  `base_id`, `extra`, `context`) mean the same in all of them; a domain's own
  option (`min`/`max`/`start`/`end` for a curve, `y_axis` for a roll, `until`
  for a timeline) is named once and documented with `edit`.
- **Where one structure has several presentations** (a sequence as a roll or
  as a score), `view` chooses which and the structure gives the default; it is
  one option for every structure that has more than one, not a name per
  application.

A new application closes only when `edit` reaches it under this contract in
both clients, with its row in `edit`'s docstring and TSDoc.

## What is already here, and where it was recorded

| Application | In the crate | Recorded in |
| --- | --- | --- |
| multitrack editor | `multitrack`, `multitrack::editor::MultitrackEditor` | `crates/clausters-document/PLAN.md`, `O32`-`O33`; here, `X8`, `X34` |
| audio editor | `audio`, `audio::editor::AudioEditor`, its window in `samples` | here, `X1`, `X7`, `X12`-`X14`, `X28`, `X30`-`X32` |
| notes editor (the roll) | `notes`, `notes::editor::NotesEditor` | here, `X3` |
| points editor (a view, no application) | `points`, `points::editor::PointsEditor` | here, `X4`, `X10`; `docs/decisions/apps.md`, "A curve's editor is a view, not an application" |
| score editor | `score`, `score::editor::ScoreEditor` (feature `notation`) | here, `X5` |
| the undo order | `editing::Editing`, `turn` | `crates/clausters-gui/PLAN.md`, `AP7` step 4; here, `X25` |
| state and services | `application` (`Services`, runtimes, walks), `closing`, `chrome`, `forms`, `panels` | here, `X15`-`X25` |
| the engine an application holds | `crates/clausters-app-engine` | here, `X30`, `X34` |

*(The table was first written with the multitrack and a samples editor, which
the audio editor replaced on 2026-09-23; brought up to date 2026-11-02.)*

**The shape every application here has had**, and the one each milestone below
follows unless it finds a reason not to: the window and its props in the crate;
the conversation (a gesture read, applied, answered with an `Outcome`) in the
crate; the doors (`clausters_apps_*` over the C ABI, the same functions over
wasm, declared in `docs/bindings.md`); both clients' editor a handle over the
crate that keeps only what a language owns (the socket, the awaiting, writing a
payload back onto its own objects); and the standalone host linking the crate
directly. The reference implementation is read call by call and deleted as each
part crosses, never delegated to.

A milestone here can open a **track** of its own when it turns out to be larger
than one milestone; the track then lives in this file, after the milestone that
opened it.

## The milestones

- ✅ **X1 - The audio editor.** *(Requirements stated by the user 2026-09-14;
  reopened 2026-09-23 for `X1.11`, closed the same day.)*
  The samples editor becomes **`AudioEditor`**: editing samples by hand (the
  pencil, one grabbed sample) is one of its operations and `SamplesEditor` stays
  the name of that part.

  **What it has to do that nothing does yet:**

  - **Cut, copy and paste over segments**, without copying samples. What exists:
    the segments are the Python client's (`clausters/segments.py`: `Segment`,
    `SegmentRun`, `BufferSegments`) and not Rust's; the server has
    `/buffer_stitch` and `/buffer_parts` (parts end to end, read-only, no
    overlap); no `/buffer_*` command changes a buffer's length; and the typed
    clipboard (`O7`) carries samples as `f32` blobs with nobody using it for this.
  - **Mix**, which segments cannot express because it computes new samples: an
    operation on samples, so the server's (the rule `S12` states — one place
    processes audio, and it is the server).
  - **A history in memory and on disk**, because editing large files is heavy and
    memory has to be used carefully. What exists: `clausters-document`'s
    `history.rs` has the `Spill` trait with one implementation, `MemorySpill`;
    `O5` and `O11` left the disk store "for the first caller that needs it"; `O8`
    decided the server's buffer is the working copy and the log keeps the span a
    write replaced, which was decided for short strokes. The design below
    replaces that for the audio editor.

  - **A history step re-reads what it changed, not the whole take.** Today the
    samples editor answers undo and redo with `reload`, which re-reads the
    whole buffer for a stroke of a thousand samples. `/gui_ack` already carries
    `source generation` pairs that the host keeps and nothing reads, and no
    client sends one (`crates/clausters-gui/PLAN.md`, Found by use, "A generation is
    carried, stored, and read by nothing"). What it waits on is what a source
    id is on that path -- a document's source, or a widget's `buffer=N` -- and
    this application is where that is answered.

  **The design: the history holds references to immutable takes, never samples**
  *(decided with the user 2026-09-22, after a survey of how audio and multitrack
  editors keep long sessions from exhausting memory; it also settles the
  document plan's Found-by-use entry "The takes a history can still reach are
  never given back", which is the same problem seen from the multitrack).*

  **What the field does, and the one principle under all of it.** Three shapes
  exist. *Immutable blocks shared between undo states*: a track is a sequence
  of blocks of about a megabyte, a block is never rewritten (a change makes new
  blocks), every undo state is a block list, so two states share everything
  that did not change and a duplicated selection costs no disk; a block goes
  when no state names it, and the history's space is reclaimed when the project
  closes. *A temporary file per undo level*: destructive editors copy the file
  to scratch and leave undo files on disk, so memory stays flat and disk grows,
  which is why they offer a manual "clear history" and warn when the scratch
  reserve runs out. *Non-destructive over files*: material stays in files, an
  edit changes regions, a render or a glue writes a new file; the history is
  light and some cap it in megabytes, dropping the oldest states; unused files
  are **never** deleted on their own, and one clean-up goes through a
  wastebasket flushed only in a later session. In all three **the history
  names immutable audio and never copies it**.

  **What clausters already has for that shape.** The server's joins
  (`/buffer_stitch`) are that block list: spans over takes, owning no
  samples, played by the engine directly, at mixed rates. `S19`'s regions make
  every buffer a mapped file under `--shm`, so "down to disk" already exists
  and the operating system's page cache is what manages memory. `S12` keeps
  every operation over samples the server's. And `History` already carries the
  deferred-free pattern (`forget`/`released`), for structures rather than
  sources; it caps entries (256) and not bytes.

  **The rules:**

  1. **A take is immutable once a history entry names it.** Cut, copy, paste,
     delete and insert produce a new **parts list** and move no samples; undo
     goes back to the previous list.
  2. **An operation that computes samples writes a new take the size of the
     span it touched** — mix, gain, a process, and **the pencil: a new take per
     gesture**, not a write into the buffer. The parts list splices it in.
     This is the block rule (a block is never updated) at the granularity of
     the edit instead of a fixed size.
  3. **A history entry holds source ids, not samples.** For audio the file-backed
     `Spill` is no longer needed — the takes *are* the disk store; `Spill` stays
     for payloads that are not audio.
  4. **A source is given back by reachability.** The roots are the document, the
     history's entries (undo and redo halves) and the clipboard; a take no root
     reaches — because the budget trimmed the pile, or a clear-history ran — is
     freed. `released()` generalized to sources, and it is what finally enforces
     `Lifetime::Temporary`'s "dies with the edit session".
  5. **Two budgets and an explicit clear**, as the field has them: the
     entry count that exists, plus a byte budget over what **only** the history
     holds, and a "clear history" verb.
  6. **Memory or disk is the backing's decision, not the history's.** With a
     mapped region the disk is the virtual memory. A save promotes only what the
     document reaches; the rest is temporary and goes when the session closes.
  7. **A parts list is flattened in Rust** (`clausters-core` or
     `clausters-editing`): a join over a join always resolves to one flat list of
     spans over takes, so repeated edits never approach the server's four-level
     nesting limit, and every client binds the one flattening.

  **What this reopens, stated rather than absorbed.** The document plan's
  decision of 2026-08-14 ("A destructive edit writes a temporary source, and
  becomes material by being rendered") and the one of 2026-08-17 ("Does the
  working copy still lead, now that a write costs the span?") put copy-on-write
  at the edit session and wrote strokes in place, on two arguments: a per-block
  copy rewrites a megabyte for a fifty-sample stroke, and a block sequence would
  have to be flattened to be heard. **Neither holds any more**: joins are
  played as they are, and a take the size of the span is not a block. For the
  audio editor the in-place write is replaced by rule 2; whether the samples
  editor over a buffer with no document behind it keeps the in-place path is
  read when the two converge into `AudioEditor`.

  **The steps**, each closed by its own commit, in this order because each
  one is what the next is written over:

  - ✅ **X1.1 - The parts list is Rust's.** A module of `clausters-document`
    over a flat `[Part]` (the join's own recipe, `session::Location::Segments`):
    its length, the parts a span of it is, and removing, inserting and
    replacing a span -- so cut, copy, paste and a new take spliced in are one
    arithmetic, written once. `picture.rs`'s private span reading becomes a
    caller of it. Every part here is at the join's rate: a mixed-rate list is
    the multitrack's case and is not widened into this one.
  - ✅ **X1.2 - A history names the sources it holds.** An entry declares the
    sources either of its halves reaches; the history answers which of a set
    no entry names any more, reports the ones its budget or a clear let go
    (`released()`'s rule, for sources), and trims by a byte budget over what
    only it holds. The roots it does not know -- the document, the clipboard
    -- are the caller's, and the question is asked with them.
  - ✅ **X1.3 - `AudioEditor`: the turns over a take made of parts.** Cut,
    copy, paste and delete over the selection as new parts lists; the pencil
    as a new take per gesture, spliced in; each turn answering the steps to
    carry out (allocate and write a take, restitch the drawn join, free what
    the history released) with the buffer numbers the caller hands in.
    *Landed as `clausters_apps::audio`, seated in `editing::Editing` as
    `Member::Audio`, with three answers taken on the way:* a take's source id
    is **its buffer number** (the question `X1.7` names, answered for this
    application); a **paste writes a new take** from the block the host's
    clipboard carries, since the clipboard is the host's and travels as
    samples -- a paste of what this editor itself cut could name its parts
    instead, and that is left open; and `/buffer_alloc` gained a
    `sampleRate`, so every new take is at the edited take's rate whatever
    the server runs at. A stroke over a take wider than one channel starts as
    the frames it was drawn over, copied out of the join by the server
    (`/buffer_gen copy`, which now reads only the span).
  - ✅ **X1.4 - Mix**, as the server's verb over two spans into a new take.
    `/buffer_mix` adds another buffer's frames into a span (the source may be a
    join); the editor's `mix` copies the frames under the block into a new take,
    writes the block into a scratch buffer it frees in the same steps, and mixes
    one into the other.
  - ✅ **X1.5 - The doors and both clients**: the C ABI, wasm, the Python
    `AudioEditor`, its web port, the standalone host; `docs/bindings.md`.
    The host's **cut puts nothing on the clipboard** (`ClipVerb::Cut` only
    reports the span): a cut is a copy and a removal, and the copy half is
    the host's to make, as its copy already is.
    *Landed with no new symbol*: the context's JSON door already carried any
    verb, so `openAudio` and `bytes` reach both clients through
    `clausters_apps_editing_call`, and a turn and a step answer `freed` under
    the member whose server the takes are on. `AudioEditor` in both clients
    walks the steps, tops up the buffers before every turn and frees what
    comes back; the host's cut now copies first, and **Ctrl+Shift+V** reports
    `"mix"`. The standalone host has no audio editor, and with the multitrack
    and the audio editor separate applications (`X1.9`) it has no box to
    open one from; running it there is its own question.
  - ✅ **X1.6 - Disk**: takes as regions under `--shm`, the browser's
    backing decided. *(Saving moved to `X1.9`, where it is what reaches the
    multitrack.)*
    **Decided with the user 2026-09-22: the browser uses its file system
    (the origin's private one, which `/buffer_write` and `/buffer_allocRead`
    already reach in a page) within the quota it is given.** That makes the
    backing **one rule on both platforms**, written once in the crate: a
    take only the history holds is **spilled** past a resident budget --
    written to a scratch path (`/buffer_write`, float, so the samples come
    back exact) and freed -- and a step whose list reads a spilled take
    reads it back (`/buffer_allocRead`) before the join is stitched. Its
    buffer number stays the take's identity while it is on disk. It helps
    natively too: a region under `--shm` lives in `/dev/shm`, which is
    memory. The byte budget stays the bound on everything the history
    holds, spilled or not, and a write the server refuses -- a quota full --
    leaves the take in memory (the member is told it was `kept`). The
    scratch directory is the caller's to name and clean up; a file is named
    by its endpoint incarnation, composition namespace and buffer, so two
    compositions do not overwrite each other's stored sources.
    *Landed as the context's `resident` budget beside `bytes`: a turn and a
    step answer `stored` (the steps that write a take and free its buffer),
    a step that needs one back reads it before stitching, and a take freed
    from disk gives back its number without a `/buffer_free`. Both clients
    take `resident_bytes`/`residentBytes` and a `scratch` directory (a
    temporary one natively, one named after the join in a page); checked
    against a real server, where a take written out and read back returns
    exact.*
  - ➡️ **X1.7 - A step re-reads what it changed** (the `/gui_ack` generation,
    above). **Moved to `X2` with the user 2026-09-22**: it was written for an
    editor that writes a buffer in place, and the audio editor is not one --
    every edit stitches its join again and a cut moves everything after it, so
    re-reading the whole join is the right answer there.
  - ✅ **X1.8 - The books and the example** that is this milestone's manual
    test. `edit_audio.py` / `edit-audio.html`; both clients' composition
    chapters and `docs/architecture.md`. The script was checked by hand
    (2026-09-22): cut, undo and redo, copy, paste at the cursor.
  - ✅ **X1.9 - Saving the edited take.** **Reshaped with the user
    2026-09-22**, twice that day: the multitrack and the audio editor are
    **separate, incompatible applications** -- no box of the multitrack
    opens the audio editor, and nothing either does reaches the other. **A
    save writes over the file the take was read from**, and a save-as writes
    another file, which a later save writes over (`docs/decisions.md`). The
    editor's `save` writes the join through its parts (`/buffer_write`), as
    float unless told otherwise; Ctrl+S over its window is the same save.
    Checked against a real server: a cut take saved over its file reads back
    at the cut's length.

  - ✅ **X1.10 - The multitrack opens no editor over a box** *(decided with
    the user 2026-09-23)*. The multitrack edits non-destructively -- where
    things are, never the files or buffers a box reads -- so a double click
    on a box is a press like any other, and the `enter` outcome, the `box`
    verb and both clients' `enter` went. The applications are distinct and
    have distinct purposes; the rules of use that keep an application
    coherent are not what this crate implements. What it implements is what
    the audio editor can edit.
  - ✅ **X1.11 - The audio editor over a server buffer, with the pencil as
    one of its operations.** *(Stated by the user 2026-09-23.)* What the
    audio editor edits is **a file or a server buffer**, and `SamplesEditor`
    -- drawing samples by hand -- is a function of it rather than an
    application beside it. Over a buffer, **saving is rewriting the buffer's
    contents, or creating a new buffer**; reusing the buffer while it is
    being edited sounds a glitch, which is the user's to avoid and not the
    editor's to prevent. So the editor edits a private copy of what it opened,
    and the buffer it came from is written only by a save -- the rule the file
    already follows.
    *Landed 2026-09-23*: `open` makes the private copy (a buffer the caller
    hands over) and the history names only that; `save` takes a
    `Target::File` or a `Target::Buffer`, rewrites a buffer whole at the
    take's length through the join, and a save-as moves the target. Both
    clients' `save` take `path` or `buffer` (a `Buffer`, or `True`/`true`
    for a new one). Checked against a real server: a cut saved over its
    buffer leaves it at the cut's length, and an undo after it is whole.
    **And the samples editor is no longer an editor of its own** (with the
    user, 2026-09-23): `edit(buffer)` opens the audio editor in both
    clients, `SamplesEditor` and its member of the context went, and the
    `edit_samples` example pair with them -- `edit_audio` is the example. What
    stays of it is what the audio editor uses: the window a take is drawn in
    (`clausters_apps::samples`) and the reading of a stroke
    (`clausters_editing::samples`).

  **Open, and not decided here:** the browser has no mapping, so whether its
  history stays in memory under the byte budget or goes to OPFS; the budgets'
  defaults; where the segment model lands in Rust, given that
  `clausters/segments.py` has to come down to the core by the non-divergence
  rule; what a source id is on the `/gui_ack` path (above); how many takes a
  long day of pencil strokes leaves, and whether a gesture's take is coalesced
  with its neighbour's when the two are adjacent.

  **Related, each where it is written:** the audio editor as an analysis tool, in
  panes and layers (`crates/clausters-document/PLAN.md`,
  `O24`); the layer stack (`crates/clausters-gui/PLAN.md`, `A5`-`A7`); spectral selection,
  the lasso and spectral drawing (`docs/history/plans/gui.md`, "D track").

- ⬜ **X2 - The buffer editor: drawing a table by hand.** *(Proposed by the user
  2026-09-14, on the samples editor as its model.)* A buffer on the server drawn
  and edited by hand — the manual counterpart of `/buffer_gen`, which computes the
  same tables from a formula. *(2026-09-23: the samples editor this was modelled
  on is gone -- a buffer opens in the audio editor, which edits a copy and
  writes it back on a save. What remains of its path is the in-place write,
  `/buffer_setRange` through `clausters_editing::samples::write_steps`, and
  whether a table is drawn in place or through the audio editor is this
  milestone's first question. *2026-11-02:* the second half of that question
  is gone too: since `X34` the audio editor opens no server buffer (its
  takes are files on the engine its application holds), and `write_steps`
  has no caller but its own tests. A table drawn by hand needs a path of its
  own to the buffer it edits.)*

  **A history step re-reads what it changed, not the whole buffer** *(moved
  here from `X1.7`, 2026-09-22)*. An editor that writes a buffer in place --
  as this one may, and as the samples editor did -- answers undo and redo
  with `reload`, which re-reads the whole buffer for a stroke of a thousand
  samples. `/gui_ack` already carries `source generation` pairs that the host
  keeps and nothing reads, and no client sends one. What
  it waits on is what a source id is on that path -- a document's source, or
  a widget's `buffer=N`; the audio editor answered it for itself while its
  takes were buffers (their ids were their buffer numbers), which is the
  precedent to read first, though its takes are files now.

  **What a table is on this server, and what the editor has to respect**
  (`docs/schemas.md`, "Table generation and the wavetable format"):

  - `sine1`/`sine2`/`sine3` build **periodic** tables, `cheby` a transfer curve
    over `x∈[−1,1]` that holds its endpoint, `copy` overlays another buffer, and
    `env` discretizes a break-point curve through the same shape math `EnvGen`
    plays.
  - The `flags` pack `normalize` (1), `wavetable` (2) and `clear` (4).
  - A **wavetable-format** buffer does not hold the values: it holds interleaved
    offset/slope pairs, so an `N`-sample buffer is `N/2` points. Values drawn
    straight into one would be read wrong by `Osc`/`VOsc`/`Shaper`.

  **Open, and not decided here:** where the conversion to the wavetable format
  lives when the values are drawn (a core function the write calls, or a
  `/buffer_gen` command that takes the values); whether the flags are offered as
  `gen` offers them; whether the hand draws samples, or edits the parameters a
  command takes (a bar per harmonic for `sine1`, a point per segment for `env`,
  which is the `bpf` the curve editor already is); which picture draws a table.

- ✅ **X3 - The notes editor.** *(Decided by the user 2026-09-14: the notes editor is
  complex, so it is worth making an application, since implementing it twice
  would be no good at all.)* The editor behind the `pianoroll` — a
  MIDI editor — written once here. When this milestone opened it was
  `NotesDomain`, `NotesView` and `NotesEditor` in both clients (deleted by
  `X3.7`) (`clausters/gui/editing/events.py`,
  `src/gui/editing/events.ts`), over the host's `notes` element (the largest
  element after the multitrack and the signal family).

  **The question it opened is the one `O26` left:** the events view is shaped out
  of the **client's own objects** — a `Timeline` of `OscItem`/`MidiItem`, read
  through the client's `_pitch`, `_velocity` and `_label_of` — which is why it did
  not move with the other projections (`crates/clausters-document/PLAN.md`, `O26`).
  **Settled with the user 2026-09-27**, as follows.

  **The principle: a roll is a plane of events, time on X and a domain on Y.** It
  behaves as the multitrack does, and what changes is the domain of the data: a
  note is a region (a start, a length, an identity of its own); the Y axis is a
  *value* of the event where the multitrack's is a containment (the track); a
  track's automation is the roll's CC, bend and pressure lanes; a region's
  automation is a note's own expression (MPE), drawn inside the box; a region's
  gain is the velocity, drawn **inside the rectangle** (the velocity lane goes);
  a source several regions point at is an `EventSequence` several regions share.
  What is shared is the gesture machine, not the element: what `(dx, dy)` means
  is the domain's, so the `multitrack` and `notes` elements stay two.

  **The Y domain is data**: the key it reads and writes, a scale (linear, log,
  categorical), a ruler, a grid and a quantum. MIDI note first; then **Hz** — the
  same magnitude in another coordinate, drawn on the log scale the spectrogram
  already has (`freq_scale`, `display_to_hz`), the "analog score" whose precedent
  is Xenakis's UPIC; then n-TET, a drum map, any numeric control. An expression
  whose target is the Y key is drawn in the plane as a trajectory (a glissando in
  Hz, an MPE per-note bend); the others go normalized inside the box. Events
  without the Y key go to another lane (raw OSC as marks, CC as curves).

  **Decisions:**

  - **What the roll edits is the document's, in Rust**, with an id per event:
    the **`EventSequence`**. A `Timeline`, a `.mid`, a recording and the
    multitrack's notes region all open into it.
  - **The editor edits the rendered object, with no copy.** The client object is
    a handle over the Rust structure; there is no mirror and no write-back onto
    the source `Timeline`, and the editor sounds with **its own playback**.
  - **A `Timeline` has two states that coexist and are not reconciled.** Before
    it plays it is client code (playables, generators, nesting, a tempo curve);
    after, concrete data. **`render_events`** is the one-way change between them
    (`timeline.render_events(...)`, `pattern.render_events(...)`): no timeline is
    rebuilt from its values, no callable from its result. So **`edit(timeline)`
    changes behaviour**: it renders the timeline and opens the sequence — said in
    the books and in `edit_notes`.
  - **An event becomes concrete data when it plays**: a client object becomes a
    data value (a node, a buffer number). The time is not lost: the data keeps
    its times in **beats** and carries the flattened tempo map, as a `.mid` does.
  - **`Event` and its semantics go to `clausters-core`**, and the client `Event`
    stays a dictionary that calls them: key families (pitch `freq` / `midinote`
    / `degree` + `alter` + `scale` + `octave` + `root`; level `amp` / `velocity`
    / `db`; length `sustain` / `dur` / `legato` / `stretch`; MIDI `channel`,
    `program`; the notation keys), **coherence between keys** (editing `freq`
    updates `midinote` and back), a `type` (`note`, `rest`, `midi` with
    `midicmd`, `osc`), and a render per destination (`/synth_new` and its release;
    MIDI messages; an OSC message to another application).
  - **`MidiItem` and `OscItem` become `Event`s of their `type`**, not a class
    hierarchy — what the roll edits and what a rendered timeline holds.
  - **A degree is altered by its own key, `alter`**, in semitones (real, for
    microtones; 0 by default; reserved, never sent to a synth) — MusicXML's name,
    since `accidental` is already notation's (the courtesy sign). Core gets
    `degree_to_midinote(degree, alter, octave, root, scale)` and its inverse
    `midinote_to_degree(midinote, octave, root, scale, spelling) -> (degree,
    alter)`, which coherence uses when the roll moves a note written by degree;
    `spelling` picks sharp or flat. A fractional SuperCollider-style degree and a
    `(degree, alter)` tuple are accepted as input and normalized to the two
    keys, so pattern arithmetic stays on integers. Today's `degree_to_midinote`
    drops the fraction and truncates negatives toward zero; that is fixed here.

  **The conversions pivot on `Event`:** `Timeline` → sequence (rendering, one
  way, in the clients over the Rust type); `.mid` both ways in `clausters-midi`
  (which only writes today: note on/off pairing, CC to curves, tempo); live MIDI
  through a recorder in `clausters-midi`; `Score` ↔ sequence through
  `notation::interp::Note`, which already carries `pitch`, `amp`, `sustain`,
  `spelling` and `marks`; and Event → OSC for a synth in the core. `MidiScore`
  and `OscScore` stay what is compiled from a sequence for a file or an offline
  render, not what is edited.

  **The steps**, each closing with its commit, in this order because each is
  written on the one before:

  - ✅ **X3.0 - Before the editor.** The float velocity the host read as 100
    ("A roll's edit sends every note at its velocity's amplitude", Found by use),
    and a timeline on a server transport hearing an edit (`C54`). `C54` was
    closed 2026-10-03 without its by-ear pass, and its edit half removed.
  - ✅ **X3.1 - `Event` in the core**: families, coherence, `alter`, `type`,
    render per destination; the C and wasm doors; both clients delegate and
    delete their own derivation (`midinote()`, `freq()`, `sustain()`, velocity ↔
    amp exist twice today, `seq/event.py`, `seq/event.ts`); parity vectors.
    *(Shipped 2026-09-27: `clausters_core::event` and `event::render`. The
    synth's messages, the MIDI messages and a MIDI message read back as an
    event are the core's; `OscItem` and `MidiItem` are events of type `"osc"`
    and `"midi"`, made by a function of that name in both clients, and a
    document's older `{"osc": ...}` / `{"midi": ...}` spelling still reads. The
    editing crate's intake writes a moved note through the core's coherence, so
    a note written with `freq` or by degree follows the drag.)*
  - ✅ **X3.2 - `EventSequence` in the document**, replacing today's
    `events::Events` (opaque `{at, data}`, identity by position): events with
    ids, beats and the tempo map, curve lanes with the existing `Automation` on
    a beat axis, a note's expression as `Automation` relative to its start (so
    M35 is provided for), unknown keys kept, a `Session` source a region can
    point at. The handle in both clients: a playable, written to `.mid`, opened
    by `edit`.
    *(Shipped 2026-09-27: `clausters_document::events::EventSequence`, its
    id-naming vocabulary (`add`, `remove`, `move`, `set` with the core's
    coherence, `keys`, `setevents`, `tempo`, and `restore` as every edit's
    inverse), `Location::Events` (session format 4), and
    `clausters.seq.EventSequence` / `seq.EventSequence` over one JSON door. A
    whole list without ids still reads and takes the ids of the events it
    matches, so today's roll keeps working until X3.5. Playing a sequence,
    writing it to `.mid` and opening it with `edit` are X3.3, X3.7 and X3.8.)*
  - ✅ **X3.3 - The conversions**: `render_events`; `.mid` (write from the
    sequence; read); `Score` ↔ sequence.
    *(Shipped 2026-09-27: `Timeline.render_events` and
    `EventPattern.render_events` play offline against a destination that
    records, in the root's beats with the timeline's map; `to_smf` /
    `from_smf` over `clausters-midi`'s new tempo writer and reader, the pairing
    of note-ons with their note-offs in the core; `notation.to_sequence`, and
    `sheet_from_timeline` reads a sequence. A tempo ramp goes to a file as the
    step at its breakpoint. `renderEvents` is asynchronous in the web client,
    whose offline session is.)*
  - ✅ **X3.4 - The shared conversation turn** ("Each editor writes the
    conversation's turn again", Found by use): the notes editor would be its
    third copy.
  - ✅ **X3.5 - `clausters_editing`**: the projection and the intake with ids,
    and the Y domain as data.
    *(Shipped 2026-09-27: `clausters_editing::notes` -- `YDomain` (key, scale,
    ruler, window, quantum; `midi()` and `hz()`), `project` (quintuples, a
    parallel `note_ids`, the marker lane) and `intake` (sextuples with the id
    first, each changed key written through the core's coherence, id 0 a new
    note). The whole-list `events` intake stays for today's roll until X3.7
    deletes it.)*
  - ✅ **X3.6 - The `notes` element**: ids on the wire (the end of identity by
    order: deleting note *k* hands note *k+1* the data of *k*), the velocity
    inside the note, the axis with a domain (MIDI note).
    *(Shipped 2026-09-27: `note_ids` beside `notes`, a report of sextuples
    with the id first when a roll has them, a copied note (a split's second
    half, a paste) reported as new; the velocity drawn as the note's fill and
    set with Shift and a vertical drag, and the velocity lane gone, with its
    `velocity` option in both clients' `pianoroll`. The axis stays MIDI notes,
    which is the domain the host already drew; a domain the host reads
    arrives with the Hz one, X3.12.)*
  - ✅ **X3.7 - `clausters-apps::notes`**: the window, the conversation with the
    edit vocabulary by id (move through the domain, trim, split, join, quantize,
    transpose, level, add, delete, duplicate), a member of `Editing`, the doors,
    both clients as handles, the standalone host. `edit(timeline)` with its new
    behaviour, the books, `edit_notes` rewritten. `NotesDomain`, `NotesView`,
    `NotesEditor`, the whole-list intake and each client's note reading
    (`_pitch`, `_length`, `_velocity`) are deleted.
    *(Shipped 2026-09-28: `NotesEditor` a member of `Editing`
    (`Member::Notes`, `openNotes`, `Effect::Notes`), editing the sequence it
    shares with the client's handle through `Arc<Mutex>` -- opened over the
    handle by `clausters_apps_editing_open_notes` / `EditingCore.openNotes`;
    both clients' `NotesEditor` a thin handle, `edit(timeline)` rendering
    first, and `edit_notes` rewritten in both. The vocabulary by id is the
    roll's gestures through `notes::intake` (move, trim, level, add, delete,
    and split/join/quantize as the roll's own keys report them); a transpose
    or a duplicate as a verb of the editor waits for a use. The standalone
    host reaches the editor with X3.9, where a notes region opens it: the
    `--session` host opens only the multitrack today, the audio editor
    included.)*
  - ✅ **X3.8 - Its own playback**: a transport of its own (as
    `AUDIO_EDITOR_TRANSPORT`), the Event → OSC render in Rust on
    `/sched_atTransport`, an edit re-planned while it sounds (`/sched_clear
    "transport" <id>` already exists), and a MIDI destination.
    *(Shipped 2026-09-28: `clausters_editing::notes_playback`, on
    `NOTES_EDITOR_TRANSPORT` (3), its doors, and both clients' `play`,
    `pause`, `resume`, `stop` and `playing` on the editor, the space bar
    included -- the window says `plays`. A replan after every edit and every
    step keeps the releases of what is sounding. The caller hands in the
    transport's clock, since steps cannot read a reply. A MIDI destination
    plays through the client's clock (`play(destination=MidiServer)`), the
    server having no MIDI output; an edit is heard there from the next play.
    A blob in a step that is not samples -- a bundle -- now travels as hex.)*
  - ✅ **X3.9 - The notes region in the multitrack**: an `EventSequence` source
    through `Content::Window`, drawn in the box and edited in the roll opened on
    it (unlike audio, `X1.10`, here the two interoperate), sounding on the
    multitrack's transport; a source shared by several regions changes in all,
    and making it unique is the pending clone verb (`clients/python/PLAN.md`,
    Future directions).
    *(Drawn and edited 2026-09-28: a region over a sequence source draws the
    notes its window reads, a notes editor over the same handle edits what it
    draws, and a session's table holds one (`Source.events`). They sound from
    one event lane on the multitrack's transport (`PLAN.md`, `T8`), outside
    the tracks' strips: a note's own `out`, with the track's mute and solo and
    the box's mute deciding what is placed.)*
    **Left, before the tick** *(listed 2026-09-28, all done the same day)*:
    - ✅ **The examples show a notes region**, in the ones that already exist
      rather than a new one (the user: an application's parts go in its own
      examples, or they scatter): `edit_multitrack` gains a track of notes, an
      `EventSequence` among its `sources`, drawn in its box and sounding from
      the transport's lane, in both clients with the same calls.
    - ✅ **The roll and the box over one sequence, by hand**: the same example
      opens the roll by a double click on the keys box (below), in the
      multitrack's context, so an edit in the roll redraws the box and is
      heard from the lane. Tested in the crate, the drawing, both clients and
      the host; the pass through real windows is the owed ear and eye check.
    - ✅ **The session keeps it**: `edit_multitrack` saves the sequence with
      `Source.events`, and `load_multitrack` reopens it with
      `{**session.load(), **session.sequences()}`, in both clients.
    - ✅ **The standalone host** (`clausters-gui --session`) binds the
      session's sequences: its owner holds one handle per sequence, the
      multitrack editor draws them, the playback's lane plays them, a save
      writes them back, and a double click opens the roll in a window of its
      own (the host leaves the window as an effect its front opens,
      `Host::take_effects`).
    - ✅ **Decision: does a double click on a notes box open the roll?**
      *Yes* (the user, 2026-09-28: "doble clic abre roll"). The one
      exception to `X1.10`, which still holds for a box of samples: the host
      reports `open <box>` for a box that draws a roll, the multitrack editor
      answers `Outcome::open` with the source when it is a bound sequence,
      and each client's editor (`open_roll` / `openRoll`) and the standalone
      host open a notes editor over it in the multitrack's context.
  - ✅ **X3.10 - The notes editor records, through `PLAN.md` `T10`.**
    *(Done 2026-12-24.)* Recording MIDI is the server's (moved to `T10` by the
    user, 2026-09-29: it is a server feature, not the editor's). What is here
    is the applications' side, over the engine they share.
    - **A track of notes** is armed and records as a track of sound does, a
      MIDI file of the multitrack's per track, with the loop's takes, the
      punch and the count, and is heard through its instrument.
    - **The roll** has `record` (`Ctrl+R`) and `arm` (`Alt+A`). What is played
      is one undoable edit of the sequence, and not a file opened in its
      place, which was the first idea here: a recording over a take adds to
      it, as a hand's notes do (`docs/decisions/apps.md`, "A recording into a
      roll is an edit of its sequence").
    - **The device** is the front's: the port, or the page's inputs, is open
      while an application takes it (`FromApp::TakesMidi`), and a message
      carries the instant it came at.
  - ✅ **X3.11 - CC lanes and per-note expression**, over `PLAN.md` `M35`.
    *(Designed with the user 2026-09-29.)* The data is there since X3.2 --
    `EventSequence.lanes` (curves over the sequence: CC, bend, pressure) and
    `Event.expression` (curves over one note, from its start), both
    `Automation`. What is missing is editing them and hearing them.

    **Two scopes, as MIDI 2.0 has them and as the multitrack already does.**
    *(Redesigned with the user 2026-09-30, replacing "heard by the event's
    type": every note of a sequence is `type: note` -- a `.mid` is paired into
    notes too -- so the type separates nothing.)* A control acts on a whole
    channel or on one note, and that is the multitrack's two places for one
    `Automation`: a sequence's **lane** is a track's automation (a function
    over time, and a note sounding reads it during its span), a note's
    **expression** is a region's (the note's own envelope, from its start). A
    note is to a roll what a region is to a multitrack, and the host already
    draws a note's curves through the clip's own `track::clip_local_view`.
    The user's framing: a note built from outside functions and a note that
    carries its own envelopes always coexist, so what the roll needs is the
    mechanism that goes from one to the other, and a roll that draws MIDI
    must draw what MIDI does -- a channel function as a lane, a per-note one
    in the note -- or it misleads; the server's resources follow the same
    abstraction. Four decisions, taken with the user:
    - **A lane has a channel.** Its target names the MIDI channel it is on
      (none: every channel), and it acts only on that channel's notes -- in
      MIDI the channel is part of a function's address.
    - **Combining the two scopes on one control**, per dimension: a bend (in
      semitones) is the channel's plus the note's, as MIDI 2.0's per-note
      bend and MPE's master channel add; any other control takes the note's
      expression while the note has one, else the lane.
    - **An expression may run past the note-off**, into the release: a note
      does not end at its off as a region ends at its end, it changes its gate
      (and in MPE its member channel still reaches it). **The note's box stays
      `at` + `dur`**, the span between its on and its off: it draws the
      message, not what sounds (the user, 2026-09-30); only the expression's
      layer may extend past it.
    - **The roll only offers what the destination can say.** Per note, plain
      MIDI 1.0 has the attack and release velocity and poly pressure and
      nothing else; MPE adds bend, pressure and timbre (each a member
      channel's message); MIDI 2.0 its per-note bend and controllers; a note
      for the server any control. A per-note curve the sequence's destination
      cannot play is not offered, rather than drawn and not heard.

    **The conversions**, the part that is missing entirely:
    - **Messages into curves**, reading: a channel's stream of CC, bend or
      channel pressure becomes a lane of step points (MIDI holds the last
      value); poly pressure and an MPE member channel's stream become the
      expression of the note on that key or channel. Only the discrete
      gestures stay events -- a program change, a sysex, raw bytes. Today
      `render::from_midi_messages` keeps every such message a `midi` event,
      which the roll draws as a marker: a function drawn as a list of labels.
    - **Curves into messages**, writing or playing MIDI: a lane as sampled
      channel messages; an expression as poly pressure or as MPE (a member
      channel per note), else refused.
    - **Channel to note**: a lane's span copied into each note's expression.
      Nothing of the note is lost; that the curve was shared is.
    - **Note to channel**: exact only while the notes do not overlap, so
      refused (or confirmed) under polyphony.

    **Heard on the server, as graphs**, by scope -- the user's direction
    (2026-09-30): a note's nodes are designed as a GraphDef per note event, as
    the multitrack and the audio editor were, applied to the events' domain. A
    **channel** is a graph instance (a track, in the multitrack's terms): its
    shared members read the channel's curves on the transport's position onto
    private control buses, shared as the channel is. A **note** is a slot of it
    (a clip): a nested graph holding the note's def beside the readers of its
    own curves on buses of its own and, where a bend is in either scope, a
    node making its pitch from the sum. Decided with the user: an instance
    **per channel**, a slot **per shape** of note (the def, the controls it
    starts with, its own curves, the channel's -- a slot's members are fixed),
    the graphs generated and named by what they hold as the multitrack's are
    by width. The voice is marked in its graph as the member the graph
    **ends** with, rather than written with a done action that frees its
    group: the def is the user's and is played outside a graph too, and a
    done action frees only the nearest group, which would leave the slot
    around the note's graph. The tabulation is the multitrack's
    (`multitrack::nodes::curves`, a curve's points on the frame axis from an
    origin), grown to take a local-to-frame map so a note's beats through the
    tempo map use it too -- one function for a region, a track, a lane and a
    note.

    **The steps**, in this order:
    - ✅ **X3.11a - The lanes and the expression in the editor.** CC lanes
      under the roll, drawn and edited as a multitrack's automation rows; a
      note's expression inside its box; its bend drawn in the plane as a
      trajectory (the pitch axis already draws a note's bend line).
      *(Shipped 2026-09-30: the sequence's vocabulary grew `lane`,
      `removelane`, `expression` and `removeexpression`, curves drawing ids
      off the events' counter; the crate projects `curves`, `layers` and
      `points` and reads a `points` report as the one curve it changed; the
      host's roll draws the lanes as rows under its plane and each note's
      curves as layers over it -- a bend over the pitches its range spans --
      all `curve` bodies; both clients' `EventSequence` add and remove them
      (`add_lane`/`addLane`, `add_expression`/`addExpression`), and both
      `pianoroll` builders take the three props.)*
    - ✅ **X3.11b - The scopes in the editor.** A lane's channel; an
      expression's layer past its note's off, the box unchanged. *(Shipped
      2026-09-30: a lane's target takes `channel`, labelled on its row
      counted from 1; a note's layer reaches its last point and a hand
      dragging that point lengthens it, the box drawn from the note's on and
      off as before. The per-note curves offered by the destination moved to
      X3.11d by the user's choice: the editor plays only on the server today,
      where every per-note control is legal, so there is nothing to restrict
      until it has a MIDI destination.)*
    - ✅ **X3.11c - Heard.** The shared tabulation; a lane's reader and bus
      mapped by its channel's notes, an expression's reader per note, the bend
      summed -- in the crate's notes playback and the multitrack's notes
      regions. *(Shipped 2026-09-30: `nodes::tabulate` and `value_at` are
      public and the multitrack's curves go through them; the core's
      `event_graph` writes the channel and note graphs and `ev.pitch`, and the
      editing crate's `note_curves` plans which notes play in which graph,
      samples every table and keeps the instances and buffers, a table a
      sounding note may read given back one plan later. The server grew a
      GraphDef member's `ends` and a lane note whose voice is a graph's slot
      (`{"graph": id, "slot": name}`, fired as `/graph_addSlot`). Placed
      events carry an id, a scope and their curves, and a placement its lanes;
      the multitrack's notes regions place a box's lanes in the box's scope, so
      its playback's `notes` takes the id spaces -- the core ABI moved to 78.
      A curve's control is its target's `control`, else `bend`, `pressure` or
      `timbre`; a bare CC drives nothing on a synth. Both `edit_notes`
      examples' lane now drives `amp`, which the default def has. The user's
      ear tests found four things, fixed before closing: a slot's release is
      its `gate` port, which the note graph now always answers (the notes
      hung); a control a curve drives is not a port, since setting a mapped
      control unmaps it (the note's own `amp` took the level back from the
      lane); a note's readers are `ev.curve`, which holds while the transport
      is stopped -- the stop and the locate after it moved every curve a
      releasing note reads, a click and a jump in pitch -- and glides 10 ms,
      so a lane edited under the play line does not step; and a note's old
      table is given back when the next pass starts rather than on the next
      edit, whose buffer number could hand a sounding note another curve. A
      slot a lane forgets before it runs now goes with its graph's state, its
      buses and its voice's `ends`. A later ear test (a loop's wrap clicked in
      a releasing note) made the graph keep the two scopes as designed: a
      note's own curves are read in its own time (`ev.local`, counting from
      its start), so a wrap, a stop or a locate leaves its envelope where it
      was, and each channel curve it reads goes through a hold (`ev.hold`)
      that its `gate` closes -- the channel reaches a note from its on to its
      off, and after that the note keeps the last value.)*
    - ✅ **X3.11d - MIDI in and out.** Messages into curves when a `.mid` is
      read (a zone's member channels into per-note curves -- the half of
      `M35`'s acceptance moved here), and curves into messages when a
      sequence is written or played as MIDI (MPE for a per-note bend). With
      the editor's MIDI destination comes the rule deferred from X3.11b: the
      roll offers only the per-note curves that destination can say, and it
      **shows which MIDI it is editing** -- 1.0, 2.0 or MPE -- which helps the
      reading (the user, 2026-09-30).
      *(Designed with the user 2026-09-30, in four parts, one commit each and
      in this order. MIDI 2.0 is in, not deferred: the `midi2` crate is
      already a dependency of `clausters-midi`, which writes a notes-only
      SMF2CLIP, and the server normalizes to MIDI 2.0 resolution while
      reading MIDI 1.0 bytes. The roll already represents what 2.0 says per
      note.)*
      - ✅ **X3.11d1 - The sequence's MIDI spec.** `EventSequence.midi`, a
        `MidiSpec` -- the user's name for it, since it covers two protocols
        and a specification over them: `"1.0"`, MPE (its zone) or `"2.0"`, or
        none -- a sequence for the
        server, where every curve is legal. Set by reading a file, changed by
        a verb in both clients (`set_midi`/`setMidi`), kept in the document.
        A spec admits the curves it can say: per note, MIDI 1.0 has poly
        pressure alone, MPE bend, pressure and timbre, 2.0 those and per-note
        controllers; a lane in a MIDI spec is a channel message (CC, bend,
        channel pressure, timbre as CC 74), never a bare `control`. A curve
        the spec cannot say is refused, and so is a spec the curves already
        there cannot be said in. The roll shows the spec in the corner under
        its keyboard, beside the ruler. *(Shipped 2026-09-30: the document's
        `MidiSpec` and `CurveKind`, the `midi` intent, the refusals; a file
        read is MIDI 1.0; the roll's `midi` prop and its caption; `midi` /
        `set_midi` and `midi` / `setMidi` on both clients' sequence. Seen by
        eye with `X3.11d2`'s example, which reads a file.)*
      - ✅ **X3.11d2 - `.mid` in and out (1.0 and MPE).** Reading: a
        channel's stream of CC, bend (through the channel's RPN 0 range, 2 by
        default) or channel pressure becomes a lane of step points; poly
        pressure the expression of the note on its key; a declared MPE zone
        (its MCM) makes each member channel's bend (48 by default), pressure
        and CC 74 the expression of the note on it, and the master's streams
        lanes over the whole zone; the RPNs are consumed, and only the
        discrete gestures (program change, sysex, raw) stay events. Writing:
        lanes as channel messages, steps as they are and ramps sampled where
        the MIDI value changes; expression as poly pressure in 1.0, or on a
        member channel per note in MPE (the zone messages first); a curve
        with no spelling refused with why. Playing a sequence to a MIDI
        destination plays the same render. *(Shipped 2026-09-30: the
        document's `events::midi`, read and write, with a round trip through
        MPE in its tests. A curve with no spelling is refused when it is made,
        by `X3.11d1`'s spec, so a write never meets one; a sequence with no
        spec is written as MIDI 1.0 and what 1.0 cannot say is left out, as an
        OSC event is, and a 2.0 sequence is written as MPE until `X3.11d3`
        gives it a file of its own. Both clients' `midi_messages` /
        `midiMessages` is the render in beats, and a MIDI destination plays
        it. The example is `editors/edit_midi_file`, a pair; the page keeps
        its file in the origin private file system.)*
      - ✅ **X3.11d3 - SMF2CLIP in and out (2.0).** The clip file whole,
        read and written: lanes as 32-bit channel messages, expression as
        per-note pitch bend, 32-bit poly pressure and a per-note controller
        for timbre. *(Shipped 2026-09-30. The timbre is the **registered**
        per-note controller 74 -- Sound Controller 5, CC 74's meaning -- not
        an assignable one, as the standard has it; a per-note CC is an
        assignable per-note controller. `clausters-midi` writes a clip of any
        UMP packets and reads one back (`write_clip_ump`, `read_clip`, MIDI ABI
        5, in wasm too); the document encodes a sequence as Channel Voice 2
        and Flex Data (`to_ump` / `from_ump`, the tempo map as Set Tempo);
        both clients' `to_clip` / `from_clip` and `toClip` / `fromClip`. The
        example pair writes the chord again as a clip.)*
      - ✅ **X3.11d4 - MIDI 2.0 into the server** *(the user, 2026-09-30:
        MIDI 2.0 has to be an input for the server, by MIDI port or by a
        playback lane -- left for later if need be, but written down as
        pending, and better now if it can be done)*. A UMP parser for
        Channel Voice 2 in the actuation; a lane's `ump` list beside `midi`;
        per-note bend, pressure and controllers reaching the note's voice
        through the per-voice path MPE zones already use. The live transport
        (UDP MIDI 2.0, ALSA's UMP) is the open decision `PLAN.md` names; if
        it does not land here, this entry stays open.
        *(The lane and the network door shipped 2026-09-30: `crate::midi::ump`
        reads Channel Voice 2 into the actuation's `ChannelVoiceMessage`,
        whose resolution was already MIDI 2.0's, and the per-note messages
        into `PerNote`; `/midi_ump` plays packets now, a lane's `ump` list at
        their positions, read among its MIDI bytes; a per-note bend retunes
        the note's voice, a registered or assignable per-note controller sets
        the control its number is mapped to. **Closed there** -- the user,
        2026-09-30: the transport is for instructions internal to the server
        for now, and that is what has to work; the lane and `/midi_ump` are
        both, and neither depends on the operating system. The port a device
        would send packets through is external input, and it moved to `crates/clausters-server/PLAN.md`, Future directions, "MIDI 2.0 from outside the server".)*
    - ✅ **X3.11e - Between the scopes.** The two edits: a lane into its
      notes' expression, and the notes' expression into a lane, refused under
      overlap. *(Shipped 2026-09-30. The user set the weight between them:
      the main case is the lane into the notes, so that an event carries as
      part of its structure the lanes that made its expression; the way back
      is wanted but does not hold in every case -- and does hold for a chord
      whose lane was given to its notes, since they all have the same curve.
      So `lanetoexpression` gives each note on the lane's channel the stretch
      its span covers and the lane goes (a bend kept beside the copies would
      be heard twice); a note with its own curve over the control keeps it,
      except a bend, which adds and is refused; and `expressiontolane` is
      refused only where two notes that sound at once differ over the time
      they share, rather than under any overlap. The document's
      `events::scopes`; `lane_to_expression` / `expression_to_lane` and
      `laneToExpression` / `expressionToLane` on both clients; the
      `edit_notes` pair gives its level lane to the notes and gathers it
      back.)*
  - ✅ **X3.12 - The Hz domain.**
    *(Shipped 2026-09-28: the `notes` element reads `axes.y.unit` `"hz"` --
    its notes, their report and its compass in hertz, converted at the wire
    to the pitch its rows are, since a log frequency is a linear pitch; the
    axis ruled by the spectrogram's own `ruler::hz_ticks` in place of the
    keys, and a drag that snaps to nothing (`boxes::snap_row` with a step of
    0). The crate's roll sends the unit and a window in hertz fitted to the
    notes, and a named domain (`"midi"`, `"hz"`) opens it; both clients'
    `NotesEditor` and `edit` take `y_axis` / `yAxis`. A trajectory in the
    plane -- a glissando, a per-note bend -- is expression, `X3.11`.)*

  **Related:** the examples that edit notes through the raw event and have no
  history (`clients/python/PLAN.md`, "Half the editors a hand can use have no
  history") -- that entry closed on 2026-09-21 with `pianoroll` and
  `pianoroll_midi` as its only survivors, and **hands them here**, because
  porting them onto the editing seam waits on what this milestone edits; configurable key bindings (`crates/clausters-gui/PLAN.md`, `G36`) and the
  interaction-vocabulary entry beside it ("The whole interaction vocabulary is
  provisional…"); and an application inside
  another (`crates/clausters-document/PLAN.md`, Future directions), which is what
  would let a notes editor stand inside a multitrack or a script's window.
  And a defect of today's write-back, fixed in the host because the host's
  reading survives this milestone: an edit in the roll rewrote every note's
  amplitude ("A roll's edit sends every note at its velocity's amplitude",
  Found by use).

- ✅ **X4 - The points editor: the automation editor seen on its own.**
  *(Undecided 2026-09-14 -- the user was in doubt: it may be good for it to
  have undo, and perhaps chrome could be added to it. Decided and done
  2026-10-02, at the user's request: it is an application, so that it adopts
  the document and can be integrated with the other editors later; it is an
  automation editor seen on its own, which is also how an envelope is made; and
  the user asked that it duplicate no code the multitrack's and the roll's
  automation already have.)* What existed: the `bpf` element, `clausters_editing::points`
  (its view projection since `O25`), and `PointsDomain`/`PointsView`/
  `PointsEditor` in both clients, a client-side editor whose history was an
  external member.

  **What it is now.** `clausters_apps::points`: the editor holds the
  document's `Automation` -- the curve a track, a region, a sequence and a
  note hold -- shared (`Arc<Mutex<_>>`) by every points editor opened under
  one key, and edits it with the `points` vocabulary (`setpoints`), the edit a
  multitrack addresses to a curve it holds as `SetAutomation`. The window, the
  value axis and the time span it keeps while open (both only grow; a declared
  axis is the floor), the turn, the entry and its inverse, and the step
  (`Effect::Points`) are the crate's. It joins the context as
  `Member::Points` through the `openPoints` verb, so no symbol crossed either
  ABI. Both clients' `PointsEditor` is a handle that keeps what a language
  owns: the socket, handing the crate the curve as the script holds it
  (`sync`), and writing back the points each edit and each step leave
  (`PointsDomain.write`), since an `Env`, a `Bpf` and a client's `Automation`
  are objects of the client's.

  **`selection` went** in both clients, with its `_observe` / `observe`
  override. A curve has no transport, so the time range a sweep leaves is the
  editor's own `span`, `(start, end)` in the curve's seconds, settable and
  drawn as the band a sweep leaves; `selected` is the points inside it -- and
  inside its value band, for a sweep with height -- as the `(t, v, shape,
  curve)` quads `to_points` speaks.

  **One reading of a point on the wire.** The conversion between a document
  point and the `t v shape curve` numbers was written four times -- the curve
  projection, the multitrack's automation out and back, the roll's curves out
  and back. It is `clausters_editing::points::{quad, point, same}` now, and
  the three read through it.

  **Left open:** the range and the selection themselves -- no hand can
  leave them and no operation of this editor reads them, since `C61`'s rule
  was decided for the multitrack, the roll and the audio editor and read
  here as one for every editor (`crates/clausters-gui/PLAN.md`, Found by use, "The
  points editor carries a range and a selection it has no use for";
  *closed 2026-10-03*: both went, with the `selection` gesture, the `span`
  and `selected` verbs and the `sel_*` props). And opening an automation a
  multitrack or a sequence holds in this
  editor, sharing it rather than a copy, is the integration this milestone
  prepares and does not do.

- ✅ **X10 - The points editor's ranges, as rules.** *(Asked for by the user
  2026-10-02, after `X4`: a points editor can be given rules with ranges --
  a normalized `Env` is time on x and amplitude on y, both from 0 to 1, and
  another curve wants another range, as an automation does; and the rules are
  the application's, integrated and visible by default; and a value readout
  like the roll's, the points' values against the rules and the shape of the
  curve being edited. Done the same day.)*

  **What exists.** Two rules for a curve's value range, written apart: the
  roll's (`clausters_editing::notes`, by what the curve automates -- a CC 0 to
  127, a bend 2 semitones either way, pressure, timbre and a control 0 to 1 --
  with a `min`/`max` on the target winning) and the multitrack's
  (`clausters_editing::multitrack`, the target's `min`/`max` over 0 to 1).
  The points editor has none: its declared `min`/`max` are a floor the axis
  grows past, so a hand drags a point anywhere, and it draws no rulers.

  **The design** *(recommended, the user agreeing)*:

  - **One rule for a parameter's range**, `clausters_editing::points::range`
    over what a curve automates, read by the roll, the multitrack and the
    points editor alike.
  - **A curve's bounds**: its values from the parameter it automates (an
    `Automation`'s target), or from what the caller declares (`min`/`max`),
    which wins; its time from what the caller declares (`start`/`end`). A
    curve that says nothing about a range (an `Env`, a `Bpf` with no
    declaration) keeps today's derived axis, which grows.
  - **A bound is a rule, not a floor**: the axis is the bound and holds, the
    host keeps the hand inside the field it draws, and the crate clamps
    every point a gesture reports into it.
  - **Visible by default**: the window draws the curve with its time ruler
    (in the curve's own seconds) and its value ruler on.
  - **A readout**, the roll's: a `curve` standing on its own reads, in its
    field's corner, the point under the pointer (its number, time and value
    against the range) or the curve's value there, and the shape of the
    segment (`clausters_core::envshape::shape_name`).

  **What shipped.** `clausters_editing::points::range`, which the roll's
  curves and the multitrack's now read (a CC automation on a track is drawn
  over 0 to 127, where the multitrack's own copy drew it over 0 to 1);
  `clausters_apps::points::Rules` (`Rules::of` the curve and the declaration,
  `keep` on every gesture), the window's rulers and the `rules` verb; the
  `target` an `Automation` carries handed to the crate by both clients, and
  `start`/`end` beside `min`/`max` on `PointsEditor` and `edit`, with
  `editor.rules` to read them; the host's `curve` readout. `edit_env` and
  `edit_curve` declare their ranges as rules, in both clients.

  **And then, by use** *(the user, the same day, over `edit_env`)*: a
  segment's shape is set as an `Env`'s is, by selecting the segment and
  choosing it from the menu that moves to a column beside the curve; the
  readout follows the hover and the edit, and sits top right; the
  selected segment is heavier and in another color, since the lit one was the
  trace's own green; the hint label the example appended goes, since an
  application carries none; and the script's controls stand in that column,
  wide enough to read as controls. Done: the host's `curve` selects a segment
  on a press (`"segment"` event, `segment` prop) and draws it in the
  selection's color, the lit one in the accent's quiet form; the application's
  window is the curve over a row of controls holding the shape menu over
  `envshape::shape_name`'s names, into which both clients append `extra` --
  first a column beside the curve, then, by the user, the row under it, the
  controls side by side in a quarter of the width (how a window's controls
  are laid out is widget chrome, a later milestone's); a choice there is an
  edit through the same path a gesture takes. The curve's readout redraws on
  hover -- a window asked for a frame per pointer move only for timelines and
  signals, never for an element that said it draws a readout -- and reads
  while a point or a segment is being edited too. The web `EditOptions` gained the `extra` the Python `edit` already
  took and the example already passed.

- ✅ **X5 - The score editor.** The third of the three applications over the
  document (`crates/clausters-document/PLAN.md`, `O24`). *(Planned 2026-10-05
  with the user, after a by-eye pass over `notation/score_editor`; the user's
  observations from that pass are the requirements below.)* ***Closed
  2026-10-15** by the user's eye and ear pass over `notation/score_editor`:
  playback, the loop over a selected measure, an edit heard while it plays
  and the cursor that follows it all work. The pass was a check of the work
  done, not of every entry: what it did not reach, and what does not work yet
  (the arpeggio tool draws nothing on a selected note), is `X11`'s.* ***Built
  2026-10-05, every step `X5.0` to `X5.9`**, to close with the user's eye and
  ear pass (the user asked to review the results and debug them once it was
  done). The first looks of that
  pass are under "Found by use" -- the page that was in no window, the
  cursor, the written breaks, the symbols, the page's head, the dialogs, a
  text typed over where it is drawn, all fixed there; note entry, built as a
  mode with an edit cursor, which is also how the second voice is written; a
  written page break, laid out in runs of pages; the ○ palette entries, each
  the model grown with its sound; a channel group edited as one; a written
  pitch that moves with the sounding one; New and Close in the File menu;
  the standalone host's playback and export. What stays open: the sound,
  which nobody has listened to.* The notation model
  and what is still open about editing a page are the N track's
  (`crates/clausters-gui/PLAN.md`: `N7` what opening a foreign score preserves, `N8`
  which element admits which edit, `N9` a score as a box of the multitrack);
  `N8` is taken here, as `X5.0`.

  **What is under it.** The model is `clausters_core::notation`: a `Sheet`
  (flat content over a metric `Grid`), its operations (`Op`, listed by
  `catalog()`), the MEI emission and the reader, the interpreter (`perform`)
  and `Score`, the engraver-driven document with its one undo stack. **An edit
  is a model operation and never the engraver's editor**: verovio lays the
  page out, the model edits it (`Score::apply` says why -- one meaning of an
  edit, reachable from a process with no engraver in it). The host's `score`
  element draws a display list, picks an element by its MEI id, drags a pitch
  and reports a place for note entry. A `Score` joins the editing context as an
  external member. The four Python examples in `clients/python/examples/
  notation/` each assemble an editor in the script -- `score_editor.py` the
  fullest: buttons per verb, a selection, an undo -- which is what this
  milestone moves into the crate, as `X3` moved the roll's.

  **The requirements** (the user, 2026-10-05, paraphrased):

  1. The edit vocabulary is organized in **palettes**, one per kind of element.
  2. Only what has a pitch drags with **ledger lines**. Today a slur, a time
     signature, a hairpin, a rest, even a measure's staff, drag and grow ledger
     lines; accidentals need checking too.
  3. Each kind of element has **its own editing behaviour**.
  4. Two **views**, chosen alternately: a **page** view, whose size is
     configurable and fixed until changed and comes from real paper sizes, and
     a **continuous** view, one system scrolling left to right with no page.
  5. In the page view, **title, subtitle, lyricist and composer** have a
     layout of text fields, and so do **footnotes**.
  6. A **menu bar** with every action the application has -- the
     transformations (transpose, retrograde, inversion and the rest) among
     them.
  7. A **toolbar with icons** for the common input values -- notes, durations,
     ties, accidentals, common articulations, tuplets, the voice (1 or 2 per
     staff) -- and the **transport** (play/pause, rewind, loop).
  8. A slur is made by choosing its **first and last notes**, not a count.
  9. **Several elements selected at once** with ctrl+click, and an edit applied
     over the range.
  10. A drag that starts on **no staff and no element pans** the view, and an
      element's **hit area follows its shape** (a spatial partition where it
      pays).
  11. The score **renders into an `EventSequence`**, so it plays on the
      server's transport. The rendering is organized by **voices and channels**
      (MPE or MIDI 2.0 where a note needs its own curve): a dynamic can belong
      to a voice, so can a crescendo or a glissando, and what is rendered
      divides into actions on a note, on a channel and on a group of channels.

  **What verovio engraves, by palette.** verovio 6.3.0's own editor
  (`editortoolkit_shared.cpp`, `editortoolkit_cmn.cpp`) edits little and is not
  the edit path: `drag` moves only an element with a pitch, `keyDown` steps a
  pitch or a value, `insertNote`/`insertRest`/`insertMeasure` and its cursor
  write notes, `insertControl` attaches any control event to a start and an end
  id, `set` changes any attribute and `delete` removes. What it does define is
  the **set of elements it engraves** (its `ClassId` families: layer, control
  and system elements), and that set is where the palettes come from. *(The
  user, 2026-10-05: the model is ours to make, and its elements are the ones
  verovio has.)* So the division is fixed: **the elements are verovio's** --
  what a palette offers is an element verovio engraves, under its MEI name --
  and **the model and its verbs are ours**. ● the model holds it today; ○ the
  palette waits on the model growing it -- an item or a field, its emission and
  reading, and an `Op`. *(Every ○ entry was grown 2026-10-05, "The ○ entries
  are notation the model does not hold" under "Found by use"; each now names
  where the model holds it.)*

  - **Notes and rests** (the toolbar's input)
    - ● `note` -- one pitch with a written value, the element entry writes.
    - ● `chord` -- several pitches sharing one stem and one value.
    - ● `rest` -- a silence of a written value.
    - ● `mRest` (read as a rest) -- a rest filling a whole measure, centred in
      it whatever the meter.
    - ● `multiRest` (`Grid::multirests`, `SetMultirests`) -- several empty
      measures drawn as one numbered bar, the usual sight in a part.
    - ● `space` (read as a rest) -- time a voice holds without drawing
      anything.
    - ● `dots` -- augmentation dots, part of the value (the item's ratio).
    - ● grace notes (`grace`: `acc`, `unacc`) -- an ornamental note that takes
      no time from the bar.
    - ● `tuplet` (as exact ratios) -- a group played in the time of another
      count, three in the time of two.
    - ● `beam` (read; the engraver's unless written, `N7`) -- notes joined
      under one beam.
    - ● `bTrem` / `fTrem` (`Marks::tremolo`; the `ftrem` spanner) -- a tremolo
      on one note, or alternating between two.
  - **Accidentals and pitch**
    - ● `accid` (`alter`, and `forced` for a courtesy sign) -- a sharp, flat,
      natural or double, written or implied by the key.
    - Transposition, the octave and enharmonic respelling are verbs over notes,
      not elements (`Transpose`, `MoveSteps`, `SetPitches`).
  - **Articulations** (`artic`)
    - ● the marks of attack and release by their MEI names -- staccato,
      staccatissimo, accent, tenuto, marcato, stress, spiccato -- and the
      technique marks MEI names beside them (up-bow, down-bow, harmonic, snap,
      open, stopped), each a sign on one note.
  - **Ornaments**
    - ● `trill` -- a rapid alternation with the note above, with a wavy line
      when it lasts.
    - ● `mordent` -- one quick alternation with the note above or below.
    - ● `turn` -- the four-note figure around the main note.
    - ● `fermata` (an ornament in the model, a control element in MEI) -- a hold
      of no fixed length over a note, a rest or a barline.
    - ● `ornam` (`Marks::ornament`, any name past the four) -- any other
      ornament, named by its glyph.
    - ● `arpeg` (`Marks::arpeggio`) -- a chord rolled from its lowest note up,
      or down.
    - ● `gliss` (the `gliss` spanner) -- a slide drawn as a line from one note
      to the next.
    - ● `breath` / `caesura` (`Marks::breath`) -- a breath, and a full stop of
      the line.
  - **Lines between two notes** (spanners, made from a selection's first and
    last notes)
    - ● `slur` -- a curve over a phrase, from a first note to a last.
    - ● `tie` (the item's `tie`) -- two notes of one pitch joined into one sound.
    - ● `lv` (`Marks::ring`) -- a tie into nothing: let it ring.
    - ● `hairpin` (`crescendo`, `diminuendo`) -- a wedge for a gradual change of
      loudness.
    - ● `phrase` (a spanner, as are the four below) -- a phrase mark distinct
      from a slur, for analysis.
    - ● `octave` (`8va`, `8vb`, `15ma`, `15mb`) -- a line moving the written
      notes by octaves.
    - ● `pedal` -- the sustain pedal pressed and released, as signs or a
      bracket.
    - ● `bracketSpan` (`bracket`) -- a bracket over a stretch of notes.
    - ● `beamSpan` (`beamspan`) -- a beam across a barline or across staves.
  - **Dynamics and text over the music**
    - ● `dynam` (one per note today) -- a level, `pp` to `ff`, `sf`, `fp`,
      under the staff.
    - ● `tempo` (a `Control`, as are the two below) -- a tempo mark, as words,
      as a metronome value or both.
    - ● `dir` -- a free direction ("dolce", "pizz.") at a point in time.
    - ● `reh` -- a rehearsal mark, a letter or number in a box.
    - ● `fing` (`Marks::fingering`) -- a fingering number over a note.
    - ● `harm` (`Marks::harmony`) -- a chord symbol or a figured bass over the
      staff.
    - ● `syl` / `verse` (`Marks::lyrics`) -- lyrics, a syllable under a note,
      verse by verse.
  - **Measures and structure**
    - ● `measure` (the grid) -- the bar: inserted, removed, selected as a range.
    - ● `meterSig` (`SetMeter`) -- the time signature, at the start or as a
      change.
    - ● `keySig` (the sheet's key, and `Grid::keys`, `SetKey`) -- the key, and
      a change of it inside the score.
    - ● `clef` (`Staff::clef`, and `Staff::clefs`, `SetClef`) -- a staff's
      clef, and a change of it inside the staff.
    - ● `barLine` (`SetBarline`) -- how a measure ends: single, double, final,
      repeat start or end, dashed, invisible.
    - ● `ending` (`Grid::endings`, `SetEnding`) -- first and second endings
      (voltas) over measures.
    - ● `repeatMark` (`Grid::marks`, `SetMark`) -- segno, coda, da capo and dal
      segno.
    - ● `mRpt` / `beatRpt` (`Grid::repeats`, `SetRepeat`; `Marks::beat_repeat`)
      -- repeat the previous measure, or beat.
    - ● `sb` / `pb` (`SetBreak`) -- a system or page break the writer asks
      for.
  - **Staves**
    - ● a staff's line count, its label (the instrument's name, and its short
      form) and a transposing staff (`Staff::lines`, `label`, `abbr`,
      `transpose`, `SetStaff`). What a staff of other than five lines means
      for pitch is still open ("A selected staff is edited by its line
      count", `crates/clausters-gui/PLAN.md`, Future directions).
    - ● `staffGrp` (`Sheet::groups`, `SetGroups`) -- a brace or bracket
      grouping staves (a grand staff, a section).
    - ● voices (`ToVoice`) -- a second line on one staff.
  - **The page's text** (`pgHead`, `pgFoot`)
    - ● title, subtitle, composer, lyricist, arranger, translator, copyright
      and footnotes (`Header`, `SetHeader`).

  **The transformations are the menu's too.** Every operator in `catalog()`
  -- `transpose`, `invert`, `retrograde`, `repeat`, `stretch`, `concat`,
  `stack`, `insertMeasures`, `removeMeasures`, `setMeter` -- is an entry of a
  **Transform** menu, acting on the selection (its `Span`: the measures it
  covers, or all) and asking for its parameter where it has one (an interval, a
  factor, a count) in a small dialog. Each is one undo step, as every `Op` is.

  **Each kind of element, and what a hand does to it** (`N8`'s answer, for
  this application):

  | Element | Press | Drag | Ledger lines | Keys |
  | --- | --- | --- | --- | --- |
  | note, chord | selects | vertical: diatonic pitch | yes | up/down a step, ctrl an octave |
  | accidental | selects its note | its note's pitch drag | its notehead's | its note's |
  | rest | selects | none | no | -- |
  | slur, tie, hairpin, other spanner | selects | none: its ends are notes, re-chosen from a selection | no | -- |
  | dynamic, articulation, ornament | selects the mark on its note | none | no | delete removes the mark |
  | clef, key, meter | selects | none | no | a palette entry or the dialog sets its value |
  | barline | selects | none | no | a palette entry sets its kind |
  | staff lines | selects the staff | none | no | -- |
  | page text | selects | none | no | a double click edits it |
  | blank paper | clears the selection | pans the view | -- | -- |

  Where a page takes note entry, a press on a staff's blank space writes a
  note (as today); a press off every staff pans. Where an element sits on the
  page is the engraver's, so no element is placed by dragging it -- the same
  line the N track draws when it refuses to store a layout nobody chose.
  **The rule lives in one place**: the display list carries each id's
  **kind** (the SVG class the walk already reads, `is_element_class`) and
  `clausters_core::notation` holds the table of what a kind admits, which the
  host reads -- never a list per client.

  **Selection.** A click selects one element; ctrl+click adds or removes one;
  shift+click extends a contiguous range in time, across the staves it spans
  (the field's convention, beside the user's ctrl+click); a click on a
  measure's empty space, where entry is off, selects the measure. The host's
  `selected` becomes a list. Every palette and menu verb applies to the whole
  selection, and a spanner is made from its first and last notes in time.

  **The hit area.** Today each primitive is one box (an ellipse for a
  notehead), searched linearly, with the smallest sounding element first. It
  becomes the **shape that is drawn** (`E22`'s rule): the point is tested
  against the element's own tessellated triangles, which `tess.rs` already
  builds, with a hit slop for hairlines (a slur, a hairpin, a stem) measured as
  a distance to the stroke. In front of that, an index over the boxes, built
  once per display list since a page does not move between engravings. The
  user named binary space partitioning; a page is static and every query is a
  point, which a bounding-volume hierarchy or a grid per system also answers,
  so the structure is chosen by measuring hover over a full page.

  **The two views.** A `one of several` entry in the View menu and a segmented
  control on the toolbar switch them; the selection and the measure in view
  survive the switch.

  - **Page.** The paper is fixed until it is changed: a window resize shows
    more or less of the page and never re-flows it, and zoom is the view's
    transform rather than a new engraving. Every page is engraved and laid out
    in the score's `plane`, one after another. The engraver's options carry it
    (`pageWidth`, `pageHeight`, the four `pageMargin*` and `landscape`, all in
    tenths of a millimetre; its default, 2100 by 2970, is A4), and the staff
    size is its `unit`, half a staff space (a staff is eight units high, so 9
    gives a 7.2 mm staff). The paper offered, from the sizes printing and the
    orchestral libraries' preparation guidelines use: A4 (210 by 297 mm), A3
    (297 by 420), B4 (250 by 353), Letter (8.5 by 11 in), Tabloid (11 by 17
    in), 9 by 12 in (the floor those guidelines set for a part), 10 by 13 in
    (the part size they recommend), octavo (6.75 by 10.5 in, choral music), and
    a custom size; portrait or landscape. The guidelines put a part's staff at
    7 to 8.5 mm and a score on 11 by 17 in or B4. Which `breaks` mode honours
    the writer's breaks and fills in the rest (`auto`, `smart`, `encoded`) is
    settled against the engraver.
  - **Continuous.** `breaks: none`: one system the length of the music, no
    header or footer, the page fitted to the content; the plane scrolls
    horizontally and the playing cursor scrolls it.
  - **Page setup is the document's**: the writer chose the paper, so it is a
    field of the `Sheet`, written into MEI as the `scoreDef`'s `page.width`,
    `page.height`, `page.topmar`, `page.botmar`, `page.leftmar`,
    `page.rightmar` and `vu.height` (the staff size), read back by the reader,
    and turned into engraver options by `engrave_options`, one rule for every
    client. The view (page or continuous, the zoom) is the window's, not the
    document's.

  **The page's text.** The engraver's running elements are `pgHead` and
  `pgFoot`, each a set of text blocks placed by `halign` (left, centre, right)
  and `valign` (top, middle, bottom), on the first page (`func="first"`) or
  on every page (`all`). Its generated header follows the field's convention:
  the title centred and large, the subtitle smaller under it, lyricist and
  translator on the left, composer and arranger on the right, the page number
  from the second page on. The model's `Header` grows into that layout: each
  field (title, subtitle, composer, arranger, lyricist, translator, copyright,
  footnote lines) in a cell of the head's or the foot's three by three grid,
  first page or all, with the convention as the default and copyright at the
  foot of the first page. It is emitted as encoded `pgHead`/`pgFoot` (the
  engraver's `header` and `footer` set to `encoded`), so what is placed is what
  is drawn. A double click on a text block edits it in place; a Page text
  dialog (`G40`'s `modal`) holds a field per cell.

  **The window** (`G37`-`G40`'s elements):

  ```
  menu bar
  toolbar: [entry] [whole ... 64th] [dot] [rest] | [tie] [bb b nat # x] |
           [stacc acc ten marc] | [tuplet] | [voice 1|2] | [page|continuous]
           -- spring -- [rewind] [play/pause] [loop]
  [palettes: titled, collapsible groups] | split | [plane: the score, bars]
  status: the selection . the input value . bar:beat . the view
  ```

  - **Menus.** *File*: new, open (what the reader takes: MEI, MusicXML, ABC),
    save (MEI), save as, export (MIDI and a clip through the sequence, below),
    page setup, close. *Edit*: undo, redo, delete, silence, select all, select
    measure, select staff, and ○ cut/copy/paste, which have no `Op` yet.
    *View*: page or continuous, zoom in, out, to the width, to the page,
    show palettes, show toolbar. *Notes*: entry, the values, dot, rest, tie,
    the accidentals, a step or an octave up and down, respell, voice 1 or 2.
    *Notation*: slur, crescendo, diminuendo, and a submenu each for dynamics,
    articulations, ornaments, tuplets and grace notes. *Measures*: insert
    before or after, remove, meter, key, clef, barline, system break, page
    break. *Transform*: the operators above. *Text*: the page text dialog.
    *Play*: play/pause, rewind, loop, play from the selection. The keys beside
    the entries are `G36`'s table.
  - **The toolbar's state is the application's**, like the notes editor's
    cursor: the value, the dot, rest mode, the accidental, the voice and the
    tie for the next note entered, shown by the toolbar through its props. An
    articulation or an accidental pressed with a selection applies to it;
    pressed with none, to the next note written.
  - **Icons.** `G38.3`'s symbol set is seventeen shapes; note values, rests,
    accidentals and articulations are **SMuFL** glyphs, and verovio already
    has them as vector graphics: one SVG path per codepoint in its resources
    (`data/<font>/<codepoint>.xml`, read through `default_resource_path`),
    which is where a display list's glyph table comes from too. So an icon of
    this window is a SMuFL codepoint whose outline the **application** sends
    with the window, from the engraver's own resources, and the host draws it
    the way the `score` element draws a glyph. The host bundles no music font,
    and a toolbar icon is the same shape as the sign it writes on the page.
  - **A context menu** on an element is `G37.2`'s open question, a context menu
    per part of a heavy view; until it is answered the score answers with one.

  **The `Sheet` is the reference** *(decided with the user, 2026-10-05)*.
  The score's structure is the `Sheet` -- exact rational values, flat voices
  over a grid of its own, spanners over item ids, the header -- and every
  operation, the reading and the emission work on it. Events are not the
  score's representation but its render: an `EventSequence` holding a score
  would need rational time, the grid, spanners and the page as well, and every
  operation written again over events. The notation keys (`X5.7`) are what the
  events say about the page they came from, not a second model of it.

  **The score into an `EventSequence`, one way.** *(The user, 2026-10-05:
  `edit` returns what every editor returns, its handle, and not the data; the
  notation shares the `EventSequence`, so a score is turned into a roll with
  its automation; and that conversion goes one way only -- from the roll back
  to a score takes decisions, and is implemented later.)*

  - **What `edit` opens and returns.** `edit(score)` opens the score editor
    over a symbolic score, the client's `Score`, and returns the editor, as
    for every structure ("One `edit` for every application", at the top of
    this file). The edited data is read on the score passed in, and the
    editor adds nothing to the contract.
  - **The conversions are the score's own methods, not `edit`'s** *(the
    user, 2026-10-05: `edit` returns the handle to the score, and what is made
    from it afterwards is made by other functions or methods over that
    representation)*. `score.render_events()` renders it into an
    `EventSequence` -- the verb a `Timeline` and a pattern already have, with
    the same one-way meaning -- each event keeping its item's id. Opened as a
    roll (`edit(score.render_events())`), the score is notes with their
    automation, and what the roll does to it stays in that sequence: nothing
    travels back to the score. The editor's own playback renders the same way,
    inside the crate.
  - **The score is saved as itself** *(the user, 2026-10-05: the edited score
    can be saved as such)*. Its document is MEI, and what is saved is the
    edited score whole -- notes, marks, spanners, the grid, the page setup and
    the page's text -- not a render of it: reopened, it is the same page, with
    no reading to decide. From the File menu (save, save as) and by a method
    of the score in both clients, writing and reading a file; today the client
    `Score` gives its MEI as text (`mei()`) and is built from text, so the file
    verb is new, and its name follows the file verbs the other structures
    already have, settled with the code. In a page the path is the origin
    private file system's.
  - **The way back** -- a sequence read into a `Sheet`: onsets snapped to
    written values, pitches spelled, voices found, curves read as dynamics and
    hairpins, and what a sequence edited in the roll means to the score that
    rendered it -- is Future directions, "From the roll to the score". So is
    opening a sequence of plain numbers in the score editor, which is that
    reading.
  - **As a client's data.** What the editor made is in the events, so turning
    it into a client's primitive data is a later step, outside this milestone
    (Future directions, "A sequence as primitive data, by the keys chosen").
  - **Where it lives.** The conversion goes to Rust, beside the sequence's
    others (`clausters-document`, `events`, over the core's `notation`). The
    Python client's `sheet_from_timeline` and `to_timeline`
    (`clausters/gui/notation/mei.py`) are a conversion written in one client;
    `to_timeline` is replaced by this one, not ported, and
    `sheet_from_timeline` waits for the way back.

  **The notation keys, without ambiguity.** The core reserves eight
  (`clausters_core::event::render::RESERVED`): `articulations`, `dynamic`,
  `ornament`, `grace`, `stem`, `spelling`, `accidental`, `tie`, documented in
  the Python book's "Seeing a timeline as a score". That was the start; for an
  event to carry a score without loss, each key has to name one fact, in one
  unit, with one owner. What is ambiguous or missing today:

  - **The written pitch.** `spelling` (`sharp`/`flat`) is a preference, not a
    spelling: it cannot write an F flat, an E sharp or a double sharp. And
    `alter` already means two things -- the pitch family's alteration of a
    `degree`, and the model's written alteration of a step. The written pitch
    needs a key of its own (a step, an alteration and an octave as written),
    and `spelling` stays the preference used only where there is none.
  - **The written value against time.** `dur` is beats to the next event and
    `sustain` the held length; the written value is a rational in whole notes
    (a triplet eighth is exactly `1/12`). A float in beats does not say a
    tuplet exactly, so the written value, or the tuplet, needs a key.
  - **Where it is written.** `staff` and `voice` are what the interpreter
    names on every note and are not reserved -- so today they would reach a
    synth as controls. They become notation keys, and with them the channel a
    voice renders on (below).
  - **A level written and a level heard.** `dynamic` is the mark; `amp`,
    `velocity` and `db` are the level. When both are on an event, the mark is
    the source and the level is its performance, re-derived after an edit.
  - **A grace note.** It takes no time from the bar: what its `at` and `dur`
    mean has to be stated.
  - **What has two ends** -- a slur, a hairpin, a glissando -- cannot be one
    event's key alone: the start names the end by event id, or the sequence
    keeps a list of spanners over event ids, as the `Sheet` does.
  - **What is not any note's** -- the meter and its changes, barlines, the
    key, the clefs, breaks, the page setup and the page's text -- is the
    sequence's own: a notation section of the `EventSequence`, beside its
    `tempo_map`, kept by the sequence so a round trip loses nothing.

  The definition is one table, in the core, read by both clients and by the
  books' reference -- each key, its type, its unit, and which way it is read.

  **What sounds, and the curves.** The interpreter's `Note`s (`perform`: the
  written and the held length, the level, the `staff` and the `voice`) give
  each event its playing keys. **Today `perform` yields no curves**: a dynamic
  and a hairpin are folded into each note's attack amplitude, read at its
  onset, so a crescendo over a held note does not move inside it and a roll
  would see velocities and no automation. It grows to yield curves in the
  scopes below, the voices get their channels, and a glissando waits on the
  model holding one (its palette entry). The sequence plays on the server's
  transport as any sequence does (`PLAN.md` `T8`, `T9`) and is what an export
  writes as `.mid` or as a clip. What a mark becomes is the interpretation's
  (data, replaceable), and it is organized in **three scopes**:

  - **The note**: its pitch, its two lengths, its attack level (a dynamic and
    an accent), and its own curves -- a glissando as its pitch bend, a
    crescendo inside one held note as its pressure. In MPE or MIDI 2.0 these are the note's expression
    (`X3.11`); in MIDI 1.0 a curve needs the note alone on its channel.
  - **The voice, as a channel**: each voice is a channel, so what governs a
    line is a lane of that channel -- the dynamic that prevails after it, a
    hairpin as a ramp (an expression controller, by the interpretation's
    choice), a glissando of a monophonic line as the channel's bend.
  - **A group of channels**: what governs several voices at once -- a staff's
    dynamic under two voices, a pedal over both staves of a piano -- is the
    same lane on each channel of the group, made and edited as one.

  The sequence's `MidiSpec` follows from what the score needs: MIDI 1.0 when
  no note carries its own curve, MPE or 2.0 when one does (a glissando inside
  a chord); none for a sequence played only by the server, where every curve
  is legal. Which controller a dynamic or a hairpin moves, and whether a level
  is the attack, a lane or both, is the interpretation's and is shown in the
  book. A channel group is new to the sequence -- today a lane belongs to one
  channel -- so how a group is named and kept is the render's first decision.

  **The steps**, each closing with its commit, in this order:

  - ✅ **X5.0 - Which element admits which edit** (`crates/clausters-gui/PLAN.md`,
    `N8`, taken here). The display list carries each id's kind; the table of
    what a kind admits is in the core; a drag moves only what has a pitch, and
    ledger lines follow only a notehead; an accidental's press is its note's.
    The hit test on the drawn shape and its index. Host and core only, tested
    without the application. *(Done 2026-10-05. `DisplayList::kinds` is the
    engraver's class per drawn id, read off the SVG; `notation::admits` is the
    table, and today only a `note` admits a pitch drag. An accidental needed
    nothing: the walk already gives a note's parts the note's id. The host's
    hit index moved to its own module (`score/hit.rs`): each entry is tested
    as the shape it is drawn as -- a glyph's or a fill's outline, a stroke's
    distance from its line, a notehead's oval -- first exactly, then within
    the hit slop, the staff's own lines taking none; a uniform grid of two
    staff spaces narrows a press to its neighbourhood, chosen over a binary
    space partition because a page is static and every query a point. Found
    on the way: both clients sent the page through a fixed list of keys that
    had never included `systems`, so the grand-staff fix never reached the
    host; each client now has one list (`SCORE_PAGE`) read everywhere, with
    `systems` and `kinds` on it.)*
  - ✅ **X5.1 - The application in the crate.** `clausters-apps::score`: the
    window, its props and the conversation (a gesture read, an `Op` applied, a
    page sent back as the `Outcome`), the `Score` a member of the editing
    context that the crate applies. The engraver is a port the caller hands
    in (the core's `Engraver`): the standalone host links `clausters-notation`,
    a page binds verovio in wasm, and the crate links neither. The doors over
    the C ABI and wasm, declared in `docs/bindings.md`; both clients' editor a
    handle over the crate; the standalone host opens a score file. The
    script-side editor of `notation/score_editor` goes, and the example opens
    the application. *(Done 2026-10-05. The engraver port is
    `notation::AnyEngraver` -- any engraver behind a box -- so the score both
    bindings hand out and the one the app holds are one type,
    `Score<AnyEngraver>`; the C ABI's score handle and the wasm `Score` now
    wrap it shared (`clausters_apps::score::Shared`), and
    `clausters_apps_editing_open_score` / `JsEditing.open_score` open the
    editor over it. The crate's part is behind its `notation` feature:
    `score::window` (the page in a scroll over a status line),
    `score::editor::ScoreEditor` (the three page gestures, a selection, the
    value a note is entered with) and `score::verbs` (move, scale,
    articulation, dynamic, ornament, clear marks, tie, silence, delete, voice,
    spanner from the first selected to the last, and any `Op`), each verb one
    entry through the context's new `act`. Opening writes the page from the
    model when the document's ids are not the model's -- a score read from a
    foreign file had ids no item answered to, so the first press selected
    nothing. Both clients' `ScoreEditor` binds the verbs as methods (`move`,
    `scale`, ... `operate`, the escape hatch, since `apply` is every editor's
    door for the host's messages), `selected`/`select` and `value`, and
    `edit(score)` opens it. The standalone host opens one with `--score`
    under a `score` feature that links the engraver, and the package's host is
    built with it. The example opens the application, its buttons calling the
    verbs; the playback stays the script's until `X5.8`, and the slur button
    selects two notes itself until `X5.2` lets a hand do it.)*
  - ✅ **X5.2 - Selection.** ctrl+click, shift+click, the measure; `selected`
    as a list; every verb over the selection; spanners from the first and last
    notes; the Transform menu over its span. *(Done 2026-10-05. The host
    keeps a list: a plain press replaces it, Ctrl toggles the element in it,
    Shift adds it, and a modified press reports its `mode` beside the id and
    starts no drag; `selected` takes one id or a list and every one is
    highlighted. The editor answers each press with the whole selection, since
    only the model knows time: a Shift reaches from the first selected item to
    the one pressed, across the staves between (`verbs::range`), and an item
    is selected as every element the page draws it as. The emitter now names
    each measure and each staff of it (`m3`, `m3s1`, read back by the core's
    `measure_id`), so with `entry` off a press on a staff selects that measure
    (`verbs::measure_items`). `transform` hands `transpose`, `invert`,
    `retrograde`, `stretch` or `repeat` the measures the selection covers, or
    everything with nothing selected; it is a verb of both clients' editor
    here, and the menu that offers it is `X5.5`'s. Both clients gained `entry`
    and `transform`, and the example's slur is made from a selection of its
    two ends.)*
  - ✅ **X5.3 - The views and the paper.** Page and continuous; page setup in
    the model and in MEI; the paper sizes, the orientation, the margins and the
    staff size; every page in the plane; pan from blank paper, zoom as the
    view's transform. *(Done 2026-10-05. `notation::layout` holds the papers,
    the `PageSetup` -- a field of the sheet, set by the `set_page` operation,
    written into the score definition as `page.*` and `vu.height` and read
    back -- the `View`, and the one function that turns the two into the
    engraver's options. Measured against the engraver: `auto` honours a
    written break and fills in the rest, so it is the page view's mode; and
    its `scale` is a zoom of the layout, so paper is laid out at 100 or a page
    holds more music than its staff size says. The engraver port gained
    `set_options` and `page_count`, and `Score::relayout` lays a document out
    again with its history intact. A page view is every page one under another
    in one display list (`DisplayList::stacked`), each in a frame drawn as
    fills so the paper's edge is never read as a staff; the drawing is sized
    by the paper's width across the window in both views, so a staff is the
    same size in either. The window's scroll pans both ways with bars, a drag
    on blank paper pans because the page declines that press, and the host
    gained `zoom: "ctrl"` on a plane -- the wheel scrolls and Ctrl with it
    zooms -- since a plane could only do one or the other. Both clients gained
    `layout` (the window's: it is not called `view`, which is every editor's
    picture), `page` and `set_page`, and the `set_page` sheet builder. A
    second window over one score shows the layout of the last one laid out:
    the engraver is one, and that is left as it is.)*
  - ✅ **X5.4 - The page's text.** The head and foot layout in the model,
    emitted as encoded running elements. *(Done 2026-10-05. The header gained
    `arranger`, `translator`, `copyright`, the footnotes and `places`, the
    cell a field was moved to; `notation::pagetext` holds the convention
    (`default_place`), writes the fields as `pgHead`/`pgFoot` blocks placed by
    `halign` and `valign`, each under an id that names it (`t-title`,
    `t-note-2`), and reads them back. Measured against the engraver: two
    blocks in one cell are written one under the other, an encoded head takes
    over the engraver's own, so the page number is written here from the
    second page on, and with no foot written the engraver draws none. The
    walk now names a block of page text by its own id -- it carried the head's
    -- and reads a run of white space as one space, which a page number
    written as a dash, a number and a dash had shown as three words and a
    column of blanks. The editor gained the `text` verb and says a pressed
    text's field and place on the status line; both clients gained
    `set_text` and the header builder its new fields. **Editing a text in
    place and the page text dialog moved to `X5.5`**: both need the window to
    grow widgets while it is open, which is the same thing the Transform
    menu's parameter dialog needs, so the three are built there on one
    mechanism.)*
  - ✅ **X5.5 - The menu bar and the toolbar.** Every entry above; the input
    state; the icons; the transport controls. With it, from `X5.4`: a dialog
    the window opens while it is up -- the page text's fields, a
    transformation's parameter, the page setup. *(A text of the page edited in
    place on a double click was planned here and did not make it: it is the
    host's gesture, and is open under "Found by use".)* Taken in four parts,
    each with its commit:
    - ✅ **X5.5.1 - The menu bar.** *(Done 2026-10-05. `score::menu` is the
      window's `menu` value: File (the paper, the orientation), Edit, View,
      Notes, Notation, Measures and Transform. An entry that edits carries the
      editor's verb as its verb, so a pick is read by what reads a method
      call; the window's own -- undo and redo, select all, the layout, entry,
      the value in hand -- is a word, and undo is handed to the context to
      walk. The bar is sent again with every correction, since what it checks
      is the editor's state. The measure verbs it needed are new: `measures`
      (insert before or after, remove), `barline`, `break` and `meter`, each
      over the measures the selection covers. Not in it yet: Save, which
      waits for the score's file verb (`X5.8`); Play, for its playback
      (`X5.8`); Text and the entries that ask for a parameter, for the dialog
      (`X5.5.4`); cut, copy and paste, which have no operation.)*
    - ✅ **X5.5.2 - The toolbar and the input state.** *(Done 2026-10-05.
      `score::tools` is a row over the page: the value, its dot, a rest, the
      accidental, four articulations, a tie, a triplet, the voice, and the
      layout past a spring. The crate names the tools and the caller numbers
      them, so a window opened with none has no toolbar. A tool that holds
      state reports its value and one that acts its `"click"` -- a button's
      value rises and falls with the hand and is a control signal, not a
      command. The **input state** is the editor's: the value, `dotted`,
      `rest`, and an accidental **armed** for the next note and let go once it
      is written; with notes selected the accidental tool is theirs instead.
      Writing a note and its armed accidental is one entry. New verbs:
      `accidental`, and `voice` to a named one; both clients gained them, the
      input state as properties, and the methods of `X5.5.1`'s measure verbs,
      which had none. The tools are labelled in text until `X5.5.3`. Not in
      it: the transport controls, which wait for playback (`X5.8`).)*
    - ✅ **X5.5.3 - The toolbar's icons**, the engraver's SMuFL outlines.
      *(Done 2026-10-05. **Where the outlines come from** was measured: the
      engraver has no door that hands a glyph out and its data directory is
      not reachable in a page, but it draws any codepoint asked of it as a
      notehead (`head.shape`), as an outline, in both builds. So
      `notation::specimen` writes one note per codepoint, `Score::outlines`
      engraves it, reads the glyph table every page carries and puts the
      document back -- two loads, once per editor, and the same call native
      and wasm. Nineteen symbols: the seven note values, the dot, a rest, five
      accidentals, four articulations and the triplet's figure. **How the host
      draws one** keeps its rule that an icon is a glyph of the font: a
      `window` may carry `glyphs`, a codepoint to the path of its shape, and
      the font module draws a character that has one as a shape in the glyph's
      cell, as its own symbol set is -- so a tool's label is one character and
      no widget learned a picture prop. A tool whose symbol the engraver did
      not hand out keeps its text label; the tie has none in the font and
      stays text. The size an outline is drawn at (the em 1.25 body boxes
      tall) is set by reasoning and is to be judged by eye.)*
    - ✅ **X5.5.4 - A dialog while the window is up.** *(Done 2026-10-05.
      An editor answers with props and never with nodes, and a dialog is a
      node; so the three forms are **in the window from the start**, each
      alone on a page of a `stack` that shows none, and opening one is the
      stack's `index` corrected to its page with its fields corrected to what
      the score holds. The host needed nothing: a hidden page is not placed,
      and a modal `layout` on a placed one is set aside and centred as any is
      -- pinned by a layout test and written into the protocol's reference.
      `score::dialogs` holds the forms -- the page's text (the header's
      fields, and the footnotes one to a line), the page's margins and staff
      in millimetres, and the number a transformation takes (transpose,
      stretch, repeat) -- and `editor/forms.rs` what each does: a field
      reports its text as it is typed and the editor keeps it, `OK` writes
      one entry, a form that cannot be read stays up with the reason, and
      `Cancel`, Escape and the close mark take it down. The menu gained the
      entries, disabled in a window composed without the dialogs' widgets.
      **A text of the page edited in place is not in it** and is recorded
      under "Found by use": it needs the page to report a double click and to
      say where the text is drawn, which is a gesture of the host's.)*
  - ✅ **X5.6 - The palettes.** The ● entries first, as titled, collapsible
    groups. Each ○ entry is the model growing an item or a field with its
    emission, its reading and its `Op`; they are taken palette by palette,
    each its own step, and the ones not taken when this milestone closes are
    written down as open. *(Done 2026-10-05, for the ● entries.
    `score::palettes` is a column beside the page, a divider between them:
    Notes (a triplet, the two grace notes, the other voice), Accidentals,
    Articulations (the thirteen MEI names), Ornaments, Lines (slur, tie, the
    two hairpins), Dynamics (`pp` to `ff`, `sf`, `fp`) and Measures (insert,
    remove, the barlines, the breaks), which opens folded. A group is a titled
    section that folds on its strip, the host's to remember; an entry is a
    flat button labelled with the engraver's symbol where it has one, whose
    tip says what the element is in a sentence, and whose click is one of the
    editor's verbs over the selection. The entries are named by the crate and
    numbered by the caller, as the tools are -- the three sets of chrome ids
    are now one `Chrome`. The grace note had a field in the model and no
    verb: `grace` is new, in the crate and both clients. **No ○ entry was
    taken**: each is the model growing, and they stay as the list above
    writes them -- `multiRest`, the tremolos, `ornam`, `arpeg`, `gliss`,
    `breath` and `caesura`, `lv`, `phrase`, `octave`, `pedal`, `bracketSpan`,
    `beamSpan`, `tempo`, `dir`, `reh`, `fing`, `harm`, lyrics, a change of
    key or of clef inside the score, `ending`, `repeatMark`, `mRpt` and
    `beatRpt`, a staff's line count and label, and `staffGrp` -- all grown
    since, under "Found by use".)*
  - ✅ **X5.7 - The notation keys.** The table above settled key by key:
    the written pitch, the written value and the tuplet, `staff` and `voice`,
    the mark against the level, the grace note, the spanners over event ids,
    and the sequence's notation section. In the core, reserved, read by both
    clients, with its reference page in the books. *(Done 2026-10-05.
    **The spellings were the user's**: flat keys on the event, under the
    model's own names -- `pitches` for the written pitch, `value` for the
    written value -- "it can be changed later; the development has a long way
    to go and compatibility can break further on". Weighed and left: a prefix
    (`written_pitch`), MEI's `pname` (which is the letter alone there), every
    key nested under one, and an event type of its own for notation, which put
    `staff` and `voice` on an event at another level than the item's.
    `clausters_core::event::notation::KEYS` is the table: twelve keys, each
    with what it holds, its unit and which way it is read. `pitches`, `value`,
    `staff` and `voice` are new and reserved; no tuplet key, since an exact
    value says one. Two keys are the written form of what the event also
    sounds, and the table says the source: an event that states no `freq`,
    `midinote` or `degree` sounds the first of its `pitches`, in the render
    and in each client's `midinote()` alike (`written_midinote`, bound); a
    chord is one event per note. On the way to a page a slot takes `pitches`
    and `value` as they are -- an F flat and a triplet eighth now reach the
    sheet -- and reads `staff` and `voice` past. A mark is the source and a
    level its performance; a grace note takes no time of the bar. What is no
    note's is the sequence's **`notation` section**
    (`EventSequence::notation`), kept as written and read by nothing a
    sequence does, where what has two ends names them by event id. Each
    client's `NOTATION_KEYS` is the table's names, pinned by a test, and both
    books carry the table row for row, pinned too. Core ABI 82.)*
  - ✅ **X5.8 - The score into a sequence, and its playback.** *(Taken in
    four parts: `X5.8.1` the render and its curves, done 2026-10-05 and
    described under this entry; `X5.8.2` the score's file; `X5.8.3` its
    playback; `X5.8.4` the export.)* The render,
    one way, in Rust, and the Python client's `to_timeline` replaced; the
    interpreter yielding curves in its three scopes, a channel per voice and
    the channel group; saving and reading the score's file;
    `render_events` on the score in both clients, whose
    sequence opens as a roll with its automation; the score's own playback over it on a server transport (as
    `X3.8`'s), with the cursor following, the loop and play from the
    selection; export to `.mid` and to a clip.
    - ✅ **X5.8.1 - The render and its curves.** *(Done 2026-10-05.
      `clausters_document::events::score::render`, behind the crate's
      `notation` feature, bound as `clausters_core_sheet_render_events`: every
      sounding note an event, a chord one per note, with the interpreter's
      sounding keys and the notation keys beside them; a tie chain one event
      of its whole written value; each voice on a channel counted from the
      top. `notation::levels` is the interpreter grown: a staff's dynamics and
      hairpins as a function of time, which says exactly what the attacks say
      at the moments they are read. The render writes it as a controller lane
      (`dynamics_cc`, 11) unless the reading hears a dynamic in the attack
      alone (`dynamics_as`: `attack`, `curve`, `both`, the default -- an
      instrument listens to one or the other, as the two are the same fact).
      **The channel group, decided**: the same lane on each channel of the
      group, each naming the `group` in its target (`"staff 1"`), so what
      plays a lane by its channel learns nothing new and what edits them as
      one finds them by that name; an edit to one of them is an edit to the
      group (the entry under "Found by use"). The
      note's own scope yields nothing: the model holds no glissando and no
      crescendo inside one note. The sequence is MIDI 1.0 while its voices fit sixteen channels.
      What is no note's goes into the `notation` section, the spanners over
      event ids and `items` saying which item each event came from. Both
      clients' `to_timeline` and `to_sequence` are now this render -- the
      Python one written in the client is gone -- and the client `Score` has
      `render_events`. Core ABI 83.)*
    - ✅ **X5.8.2 - The score's file.** *(Done 2026-10-05. **The verbs are
      the ones a buffer has**: `Score.read(path)` and `score.write(path)` in
      both clients, the score remembering its file (`path`). It is written as
      MEI, whole, and read in whatever format the engraver finds it to be.
      **The editor touches no file**: the File menu's Save -- and Ctrl+S,
      which is the window's own -- is a turn whose outcome names the path, and
      its holder writes it: the native host on the disk, a client on the disk
      or in a page's own storage. A score with no file is asked for one by the
      file form, which Save as always opens; Open names a file the holder
      reads and hands back as the `open` verb, which replaces the score as
      one entry, the score that was there a step back. The host's own
      `--save-to` is now that path, given to the editor when it opens.
      `editor.save` and `editor.load` are the two as methods. Not in it: New
      and Close, which the menu's list names and nothing here built then --
      they are under "Found by use".)*
    - ✅ **X5.8.3 - The score's playback.** *(Done 2026-10-05. **The
      editor holds no transport**: a play is a turn whose outcome is the pass
      it asks for -- `from`, where the selection starts or the cursor was
      left; `range`, the stretch several selected items cover; `looping` --
      and a rewind is a `locate`. The window says its owner plays it, so the
      space bar and `L` arrive as its own verbs; the toolbar gained the
      transport past its spring (back to the start, play, the loop switch)
      and the menu a Play menu; the three are one switch and one pass. What
      plays is the score rendered at **the engraver's own tempo**, 120
      quarters a minute, measured: the page's cursor is drawn over the
      engraver's timemap, so the sound and the line agree with no conversion.
      Each client plays that sequence with the playback a notes editor uses
      (`NotesPlayback`: an event lane on a transport of the server's), keeps
      the one sequence and hands it the next render after an edit or a step,
      so both are heard on from where the position is, and binds the window's
      head clock to that transport. `play`, `pause`, `resume`, `stop`,
      `playing` and `transport` are the client's, as a notes editor has them.
      The standalone host has no server and plays nothing (since 2026-10-06
      it does, under "Found by use"). Open: the host's
      own `L` switch and the toolbar's are told apart by nothing -- the
      editor's is the one a play reads, and a press of `L` after the toolbar
      turned it may ask for the state it already has (one switch since
      2026-10-06, under "Found by use"); and a tempo the score
      states is not read, since the model holds none (`tempo`, in the
      palettes' open list -- read since 2026-10-05, a tempo mark setting the
      render's tempo map).)*
    - ✅ **X5.8.4 - The export.** *(Done 2026-10-05. The File menu's
      Export MIDI and Export clip name a file through the file form, and the
      turn's outcome names it and its format (`smf`, a Standard MIDI File;
      `clip`, a MIDI 2.0 Clip File -- which is what "a clip" is here: the
      sequence already writes one). Its holder renders the score and writes
      it as a sequence writes either, so nothing about MIDI is in the editor
      and what is exported is what the roll shows: the notes, a channel to a
      voice, the dynamics as each channel's expression, at the engraver's
      tempo. `editor.export(path, format)` is the two as a method, the format
      read off the extension when left out. **The standalone host exports
      nothing**: it links no MIDI file writer, and says so; the writer is the
      clients' crate (`clausters-midi`), and giving the host the same one is
      what closing that takes -- done 2026-10-06, under "Found by use".)*
  - ✅ **X5.9 - The books and the example**, both clients. *(The user,
    2026-10-05: the editing examples are gathered into one.)* `notation/
    score.py` (a drag and an undo), `notation/score_editor.py` (every verb)
    and `notation/compose.py` (the operators, now the Transform menu) become
    **one example** that opens the application, in both clients; the others go
    with the script-side editor they assembled. `score_from_data.py` renders a
    timeline into a score rather than editing one, and stays. *(Done
    2026-10-05. `notation/score_editor.py` and `notation/score-editor.html`
    are the one example: a document opened and read, operated on with the
    model's operators, opened in the application, a verb called on it from the
    script, the score saved, and its render opened as a roll. The script's own
    rows of buttons are gone *(the user: "remove the old chrome's buttons that
    were left at the very bottom and are not used")* -- the window is the
    application's whole. `notation/score.py` and `notation/compose.py`, with
    their pages, went with the script-side editor and the operator walk they
    were. The pair audits call for call. Both books' chapter on composition
    gained a section of its own for the score editor -- the page, the window,
    the verbs, the paper and the page's text, playing, the file, the render --
    where the steps before this one had each added a sentence to one
    paragraph.)*

  **Open, each decided at its step:** whether a spanner's end can also be
  dragged onto another note, beside re-choosing it from a selection; how a
  channel group is named in the sequence; each notation key's spelling
  (`X5.7`). *(Settled on the way: an accidental's press and drag are its
  note's, since the walk gives a note's parts its id; the hit index is a
  uniform grid; the page view's `breaks` mode is `smart` with its threshold at zero
  (first settled as `auto`, which the first look at the page showed ignores a
  written break -- "Found by use"); pages stack one under
  another; the toolbar's icons are the engraver's SMuFL outlines.)* `N7` (what
  a foreign score's layout keeps) and `N9` (a score as a box of the
  multitrack) stay where they are; `N9`'s double click opens this
  application.

- ⬜ **X11 - The score editor's options, continued.** *(Opened 2026-10-15 by
  the user, closing `X5`.)* The editing options and resources of the score
  editor whose behavior is not defined yet are taken up here, one by one, each
  defined before it is fixed. None is known now: the first, the arpeggio
  pressed with a note selected, was defined on 2026-12-12 (an arpeggio rolls
  a chord, the engraver draws one over two notes or more, and a note alone
  is refused with that reason).

- ⬜ **X6 - The composed views: which heavy widgets get an application.**
  *(Raised by the user 2026-09-14: it may also be worth moving some composed
  widgets, such as the scope and the waveform and spectrogram viewers.)*
  The drawing stays in the host — the crate never depends on it — so what could
  move is what each client composes around those widgets today:

  | Composition | Python | Web | Widgets |
  | --- | --- | --- | --- |
  | `scope()` | `scope.py` (251) | `scope.ts` (289) | `scope`, `phasescope`, `spectrum` over the server's taps |
  | `plot()`, and the patch window | `plot.py` (440) | `plot.ts` (550) | `plot` after an offline render; `patch` |

  and the pictures whose props are already one rule in
  `clausters_document::view::catalogue` (`waveform`, `bpf`, `pianoroll`). The
  heavy elements, for the record (`crates/clausters-gui/src/host/elements`, lines as of
  2026-09-14): `multitrack` 4963, the `signal` family (`waveform`, `spectrogram`,
  `plot`, `scope`, `spectrum`, `phasescope`) 3677 plus its GPU pipelines and frame
  slots, `notes` 1775, `curve` 803, `score` 788, `patch` 694, `keys` 547.

  **Open:** which of these are applications and which stay a client's composition;
  whether a monitor (scope, phase, spectrum, meters) is one application or several;
  and whether the heavy families -- `timeline` and `signal` -- become Cargo
  features a build can drop, as `notation` and `patcher` are *(moved here from
  `crates/clausters-gui/PLAN.md` by the user, 2026-10-04, "The heavy families as
  features", which keeps what was measured: `signal` is named in twenty-nine
  files and the timeline family in nineteen, at the frame and the pipelines
  rather than at the edges, so making either a feature is a structural change
  first)*. Which of these widgets become applications decides what a build
  could drop, so the two questions are taken together.

- ✅ **X7 - The audio editor's nodes on the server.** *(Done 2026-09-24,
  heard and seen by the user in both examples; what is left is at the end of
  this plan.)* *(Asked for by the user
  2026-09-23: the multitrack has a node design on the server, and the audio
  editor needs its own, at least to watch its amplitude on a level meter;
  the shape below is the user's, the same day.)*

  **What exists.** The audio editor sounds its take through the GUI host's
  monitor (`crates/clausters-gui/src/host/play.rs`): one `clausters-gui-take` reader per
  channel, in a group bound to the transport. The host allocates the nodes and
  holds them until another take is played or the monitor is stopped. Nothing
  measures what the readers write, and no client knows the nodes exist. The
  multitrack has what this lacks: its node system is written once in
  `clausters_core::mixer` (GraphDefs for the multitrack, the track and the clip,
  with meter and send slots), and `clausters_editing::playback` carries it out.

  **What was found without it** *(2026-09-23)*. Space over a take with no
  selection played on past the take's end, and the reader held the take's last
  sample on the output for as long as the transport rolled. It was measured at
  +0.65 after an edit left a loud last sample: a DC offset on the whole system's
  audio that nothing in the window showed. The monitor's gate now closes at the
  buffer's end (`a082e583`). It went on sounding, measured on 2026-09-24:
  only the standalone session sent the monitor's def, so a host launched
  against a script's server played an older copy that the server had
  persisted to disk. Every attached link now sends it first. The multitrack's reader has the same gap, filed on
  its own (`crates/clausters-document/PLAN.md`, Found by use).

  **The design.** The audio editor gets **a GraphDef of its own**, new, not
  the multitrack's. The two applications stay separate: what the editor plays
  is shaped like one clip, without the clip's strip. Anything the multitrack's
  defs need fixed is a separate fix.

  ```text
  editor group                       not governed: never frozen
  |- transport group                 /transport_group: frozen and thawed by the transport
  |  `- playing                      readers, one per channel of the take
  |     |                            -> [fx] effects in preview, not written to the file
  |     `-> a bus the editor owns
  `- output                          reads that bus
     |- meter                        -> a control bus: the editor's level meter
     |- declick                      a ramp on play, pause and stop
     `- out                          -> the hardware
  ```

  - **The output is outside the transport group**, because it must not
    freeze. A paused meter falls to zero rather than holding what it last
    saw, and the declick has to run across the moment the readers stop. The
    same holds for the **master input**: the input's own master, whose
    meter measures what arrives whether the transport rolls or not, so it is
    never frozen either (the user, 2026-09-23).
  - **Play and pause reach the nodes as the engine's state, not as a signal
    passed down the tree.** `/transport_play` and `/transport_stop` become
    `Cmd::TransportRun`, which pauses or resumes the governed group at the
    exact sample (`Engine::apply`), and every UGen reads whether the transport
    rolls from `ProcessCtx::transport`. So the output group needs no message of
    its own, and wrapping both groups in a parent adds nothing to how the
    state arrives. The parent is still what owns them and frees them together.
  - **The declick needs a change in the transport.** A fade out cannot happen
    after the freeze, because on that sample the readers stop producing
    anything to fade. So a stop has to become a short stopping phase: the
    governed group keeps running and the position keeps advancing while a
    ramp that a UGen outside the group reads goes to zero, and only then is the
    group frozen. A play thaws the group and ramps up. The loop's wrap is not a
    stop and gets no ramp, so a loop is heard as the material joins. A locate
    while rolling is a discontinuity, and it is correct that it is one (the
    user, 2026-09-23).
  - **The reader's window is the take.** The editor stitches the join, so it
    knows its length after every edit and states it as the readers' `span`,
    and nothing past the end sounds. The per-sample check against the buffer
    that the monitor carries today is not needed.
  - **Effects in preview**: a chain between the readers and the output, where
    an effect is heard and not written. Applying one to the take is a separate
    operation on the server.

  **The GraphDef, for review** *(written 2026-09-23; nothing of it is built)*.
  Two graphs and three SynthDefs, named with their own prefix (`ae`) so
  nothing in them is the multitrack's. `N` is the take's channel count. The
  JSON is the wire's own shape (`docs/schemas.md`, "GraphDef"), written out for
  a stereo take.

  ```text
  root (0)
  └─ editor group                  /group_new, owned by the editor; never frozen
     ├─ transport group            /transport_group on the editor's own transport (T6)
     │  ├─ ae.play2                file in focus; graph: private bus dry (2); external bus out (2)
     │  │  ├─ [source] slot group  /graph_addSlot, one per channel of the take
     │  │  │  └─ ae.reader         chan 0 -> dry:0
     │  │  ├─ [source] slot group
     │  │  │  └─ ae.reader         chan 1 -> dry:1
     │  │  ├─ [fx] slot groups     effects in place on dry, in chain order; none by default
     │  │  └─ ae.pass2             dry -> out
     │  └─ ae.play1                another open file, mono; paused (/node_run 0)
     │     ├─ [source] slot group
     │     │  └─ ae.reader         chan 0 -> dry:0
     │     └─ ae.pass1             dry:0 -> out:0 and out:1 (a mono file on both sides)
     └─ ae.output2                 graph: external bus in (2), the editor's bus
        ├─ ae.meter2               in -> two control buses (the level meter)
        └─ ae.declick2             in × TransportFade -> hardware out 0, 1
  ```

  The bus between the two graphs is one **the editor allocates** (N audio
  channels from the client's bus allocator) and hands to both as their
  external bus. A graph's private buses belong to its own instance, and the
  two graphs live in different groups, so no private bus can join them.
  `ae.output2` is added at the tail of the editor group, after the transport
  group, so it reads the bus in the same block the readers wrote it.

  **`ae.reader`** -- one channel of the take, following the transport. It is
  the multitrack's reader without the parts a take played whole does not use:
  no `at` (the take starts at the transport's zero), no `start`, no `loop`
  (the transport loops) and no `rate` beyond the buffer's own.

  ```json
  {"name": "ae.reader",
   "controls": [
     {"name": "out",  "default": 0},
     {"name": "buf",  "default": 0},
     {"name": "chan", "default": 0},
     {"name": "span", "default": 0}],
   "ugens": [
     {"kind": "TransportPos", "inputs": [{"const": 0}]},
     {"kind": "BinaryOpUGen", "op": "ge", "inputs": [{"ugen": 0}, {"const": 0}]},
     {"kind": "BinaryOpUGen", "op": "lt", "inputs": [{"ugen": 0}, {"control": 3}]},
     {"kind": "Mul", "inputs": [{"ugen": 1}, {"ugen": 2}]},
     {"kind": "BufRateScale", "inputs": [{"control": 1}]},
     {"kind": "Mul", "inputs": [{"ugen": 0}, {"ugen": 4}]},
     {"kind": "BufRd", "inputs": [{"control": 1}, {"control": 2}, {"ugen": 5}, {"const": 0}]},
     {"kind": "Mul", "inputs": [{"ugen": 6}, {"ugen": 3}]},
     {"kind": "Add", "inputs": [{"control": 0}, {"control": 2}]},
     {"kind": "Out", "inputs": [{"ugen": 8}, {"ugen": 7}]}]}
  ```

  - `span` is the take's length on the transport, in engine samples (`frames`
    times the engine's rate over the take's): the editor stitches the join,
    so it knows the length after every edit and sets `span` in the same turn.
    Past it the gate is exactly zero, and nothing is compared against the
    buffer per sample.
  - The gate is a step at both ends, with no ramp: the take's first and last
    samples are heard as they are, so a click in the file is heard as a click.
  - `Out` writes `out + chan`, so each reader lands on its own channel of
    `dry` whatever the slot hands it as `out`.

  **`ae.pass2`** -- `dry` onto `out` at unity: `In` per channel into `Out`.
  It is what an empty `fx` slot leaves sounding, and the point after the
  effects where the take leaves the play graph.

  **`ae.play2`**:

  ```json
  {"name": "ae.play2",
   "buses": [
     {"name": "dry", "rate": "audio", "channels": 2},
     {"name": "out", "rate": "audio", "channels": 2, "external": true}],
   "members": [
     {"def": "ae.pass2", "controls": {"in0": "dry:0", "in1": "dry:1",
                                      "out0": "out:0", "out1": "out:1"}},
     {"def": "ae.reader", "slot": "source", "controls": {"out": "dry"}}],
   "surface": {
     "buf":  [{"member": 1, "control": "buf"}],
     "chan": [{"member": 1, "control": "chan"}],
     "span": [{"member": 1, "control": "span"}]}}
  ```

  **The effects are a linear chain in place on `dry`** *(decided by the user,
  2026-09-23)*. Each effect reads `dry` and replaces it (`In` ...
  `ReplaceOut`), and a chain is several of them in the order they were added:
  the auto-sort counts `ReplaceOut` as a read and a write, so inserts on one bus
  keep their insertion order (`docs/auto-order.md`). **A bypass pauses the
  effect** (`/node_run 0`). A paused node writes nothing, so `dry` carries on
  as the effect before it left it, and the next effect reads that -- bypassing
  one in the middle of a chain is sound. What a bypass does not do by itself:
  switch without a click (the wet signal is replaced by the dry one between
  two samples), keep a tail (a reverb's ring stops where it is), or forget the
  past (a resumed delay plays what it held when paused). Those are the chain's
  details, below.

  **A bypass is a pause, and removing an effect is another operation**
  *(weighed with the user, 2026-09-23)*. Freeing the effect's node sounds the
  same while it is out -- the bus passes untouched and nothing runs -- but
  bringing it back differs. A chain's order is its insertion order, so an
  effect freed from the middle comes back last, unless every effect after it
  is rebuilt or the server grows a positioned insert that an auto-sorted group
  does not take today. Freeing also loses what hangs off the node: its id,
  its ports' values, a `/graph_map` onto a curve or a control bus, and its
  state, all of which the editor would have to keep and send again. A pause
  keeps all of it, and costs one message each way. Freeing gives back memory
  and nothing else, which matters for a heavy effect left out a long time (a
  convolution reverb and its impulse response). That is **removing** the
  effect from the chain, a separate verb in the editor, and not a bypass.
  Neither avoids the click of switching between the processed and the direct
  signal: that needs the ramped mix below, before the pause, either way.

  **How a bypass switches without a click** *(the user, 2026-09-23)*. Every
  effect in the chain mixes its own processed and direct signal, and the mix is
  what ramps; the pause comes after the ramp has finished:

  ```text
  dry    = In(dry)
  wet    = the effect over dry
  amount = EnvGen(ASR, linear segments, gate = on)     // 0..1, reaches both exactly
  ReplaceOut(dry, LinXFade2(dry, wet, amount * 2 - 1))
  ```

  Bypassing sets `on = 0`, waits the release time and pauses the node
  (`/node_run 0`). Since the envelope has reached exactly 0 the output is
  exactly `dry`, and the pause leaves no step. Enabling resumes the node and
  sets `on = 1`. The alternatives, and why not them:

  - **`Lag`** (a lagged control: one pole, scsynth's coefficient, -60 dB in
    `time`) is asymptotic and never reaches 0 or 1, so the pause still cuts a
    residue of 0.1% of the difference between the processed and the direct
    signal.
  - **`LagUD`** is the same one-pole smoother with separate rise and fall
    times, and asymptotic in the same way. (It was the catalog's `VarLag`
    until 2026-11-21, when that name went to scsynth's linear `VarLag`, which
    does reach both ends; the envelope stays, as it already worked.)
  - **`Line`** and **`XLine`** are linear but run once, when the node is
    created, so they cannot switch back and forth.
  - **`XFade2`** is the equal-power crossfade. The processed and the direct
    signal are correlated, so at the middle of the fade an equal-power law is
    about 3 dB loud. **`LinXFade2`** keeps the amplitude constant, which is the
    law for two versions of one signal.

  **One `ae.play` per open file** *(the user, 2026-09-23)*. The editor works on
  several files at once -- tabs, or a list of open files -- and only one of
  them plays. So the transport group holds one `ae.play` instance per open file,
  all writing the editor's bus, and **every one but the file in focus is
  paused** (`/node_run 0` on the instance). The transport's freeze is the
  transport group's own flag, and a child's `/node_run` flag is its own
  (`NodeTree::set_paused` sets the one node it names), so a thaw does not wake a
  paused file. Switching files pauses one instance and runs the other; nothing
  is rebuilt. Copying a span from one file and pasting it into another, or into
  a new empty file, is the editing context's: each open file is a member with
  its own history (`crate::editing`), the clipboard is the host's, and a new
  empty file is a member over a new take. **Decided 2026-10-17:** the editor reuses one server transport and
  locates it to the focused file's saved cursor on a switch. Each file keeps
  its selection, edits and undo/redo history.

  **`ae.meter2`** -- the multitrack's meter, the same algorithm under the
  editor's own name: `In` per channel, `Meter` with the field's ballistics
  (`clausters_core::mixer::METER_DECAY`, `METER_HOLD`), `OutCtl` onto a
  control bus the host draws. It is written once in `clausters-core` and only
  its name is the editor's. **`ae.declick2`** -- `In` per channel, times
  `TransportFade`, onto the hardware.

  **`ae.output2`**:

  ```json
  {"name": "ae.output2",
   "buses": [{"name": "in", "rate": "audio", "channels": 2, "external": true}],
   "members": [
     {"def": "ae.meter2",   "controls": {"in0": "in:0", "in1": "in:1"}},
     {"def": "ae.declick2", "controls": {"in0": "in:0", "in1": "in:1"}}],
   "surface": {
     "meter/out0":  [{"member": 0, "control": "out0"}],
     "meter/out1":  [{"member": 0, "control": "out1"}],
     "meter/decay": [{"member": 0, "control": "decay"}],
     "meter/hold":  [{"member": 0, "control": "hold"}],
     "out0": [{"member": 1, "control": "out0"}],
     "out1": [{"member": 1, "control": "out1"}]}}
  ```

  - **The meter reads the take before the declick**, so it shows the take and
    not the ramp. It still falls to zero on a pause, because the frozen readers
    write nothing and the bus is cleared every block.
  - **A mono take** is one reader, and its pass writes `dry:0` onto both
    channels of the editor's bus, so the take is heard on both sides at unity,
    as an audio editor plays a mono file. There is no pan law, since there is
    no strip. The width is the pass's to fix and not the output's, because the
    editor's bus is shared by every open file and they need not all be the
    same width.
  - **`TransportFade`** is a new UGen: the level of the transport's
    declick ramp, `1` while rolling, falling to `0` across the stopping phase
    and rising from `0` on a play. The engine publishes it in
    `ProcessCtx::transport` beside `rolling`, and with T6 it is the ramp of the
    node's own transport.

  **Acceptance:** past the take's end the output is exactly zero; play and
  pause at any frame make no click, and a loop's wrap is not faded; the meter
  shows the level while it plays and falls to zero on a pause; closing the
  window frees every node, so the node tree after a close is the one before the
  open; the same nodes in both clients and in the standalone host; the audio
  editor's example shows the meter.

  **Open:**
  - ✅ The GraphDef above, until the user has reviewed it. *Built as the
    progress entry below says, and accepted by ear and by eye (2026-09-24).*
  - The `fx` chain: moved to "Future directions", *"Effects in preview in
    the audio editor"*.
  - ✅ The stop's ramp: its length, and where the position comes to rest after a
    stop (the sample the stop was asked at, or the end of the ramp).
    *Decided by the user 2026-09-24, and shipped the same day*: the transport
    rolls in full through the ramp and **the position rests at its end**,
    where the readers stopped reading; the length is **per transport**,
    `/transport_fade <t> <samples>`, `0` (no ramp) by default, and the editor
    asks for its own. The end mark starts its ramp that long before the mark.
    `TransportFade` reads the level (`docs/decisions.md`, "A stop with a ramp
    rolls the ramp out, and rests where the readers stopped").
  - ✅ **The defs and the playback** *(2026-09-24)*:
    `clausters_core::audio_editor` and
    `clausters_editing::audio_playback::AudioEditorPlayback`, heard offline in
    `tests/audio_editor_graph.rs`. Three things moved from the GraphDef above
    while it was built. The names carry a dot before the width, as the
    mixer's do (`ae.play.2`). **The editor's bus reaches both graphs as port
    values** (`out0..` on `ae.play`, `in0..` on `ae.output`): a `/graph_new`
    at the top is handed no external bus, since it has no parent to hand it
    one. And **the output has one meter**, the level on control buses: the
    mark that waits is the `meter` widget's own ballistics, which are the
    core's. The transport is `AUDIO_EDITOR_TRANSPORT` (1) with a 5 ms ramp.
  - ✅ **Where the nodes live.** *Decided by the user 2026-09-24*: as the
    multitrack's do -- one design pattern in the repo. The defs are written
    once in `clausters-core`, the playback that makes them is the editing
    crate's, bound in C and wasm, held by both clients and the standalone
    host, and the application answers the keys with what the transport is
    asked to do.
  - ✅ **Which transport the editor takes.** Transport 1
    (`AUDIO_EDITOR_TRANSPORT`); the multitrack stays on 0. The editor group
    **follows** it (`/transport_follow`), so `ae.output` reads it without
    being frozen, and the window names it as its head clock.
  - ✅ **Whether the host's monitor goes away** *(2026-09-24)*: it stays, for
    a window with no application behind it, and it **is the same playback**
    -- the host holds an `AudioEditorPlayback` on a transport of its own
    (`play::MONITOR_TRANSPORT`, 2), so playing a take pane never moves a
    multitrack's position, and the old one-reader-per-channel def is gone. A
    window whose owner plays it says `plays` and the space bar is its
    owner's verb, the loop switch beside it; the audio editor's window says
    so, and the editor answers with the pass (`Outcome::play`).
  - ✅ **Whether the meter is per channel, and where it sits** *(taken as the
    default, 2026-09-24)*: one column per channel of the editor's bus, at
    the take's right, read in decibels off the control buses `ae.meter`
    writes.
  - The drawn play cursor of a take at another rate, and several files in
    one editor: moved to "Found by use" and "Future directions".
  - ✅ **The two cursors go together** *(the user, 2026-09-24)*: placing the
    position cursor -- a click, Home, End -- cues a stopped transport there,
    so the play cursor stands on it (`Outcome::cue`, the playback's `cue`,
    and the host's monitor alike); a rolling pass is left alone. Letting go
    of a selection puts the position cursor at its start. End is the take's
    last frame, and Home and End reach the take when the pointer is over the
    meter beside it.

- ✅ **X8 - A pass ends where the contents do, and a loop is a switch.**
  *(Done 2026-09-24; the standalone half of the multitrack's switch is
  deferred to "Future directions", below, by the user's decision.)*
  *(Asked for by the user 2026-09-24, out of the audio editor example; the
  key is the user's: "use the L key; we are not going to make chrome for
  the apps yet, and it is better for the demo to stay clean".)* Needs `T7`
  (`PLAN.md`), the transport's end mark.

  **The audio editor.** Unless the editor is looping, a pass stops at the end
  and the play cursor goes back to the position cursor: the end of the take,
  or of the selection when there is one. The monitor sets the mark there with
  the position cursor as its `return`, and frees its readers when the
  transport reports the stop. **`L` switches the loop**: looping, a selection
  plays over and over and so does a take with none. It is the editor's state,
  not a prop of the view — no chrome, no button — and a line in the status bar
  says which way it went.

  **Shipped for the audio editor** *(2026-09-24)*, in the host, so both
  clients and the standalone host have it: the monitor's pass is a
  `play::Pass`, a loop or an end with its return, and `L` is a window key of
  both fronts. The host tells the engine's end from a stop it sent by counting
  the stops it sent (`play::Follow`), since every transport command's
  broadcast says "stopped" and only a transition nobody here caused is a pass
  that ended.

  **The multitrack, optionally.** The same end, at the end of its contents:
  the latest start plus duration of any clip on any track. It is a setting of
  the multitrack's playback, off by default, computed by the crate's playback
  (`clausters_editing`) so both clients and the standalone host set the same
  mark; an edit that moves the last clip moves the mark.

  **Shipped for the multitrack as a switch** *(2026-09-24)*:
  `MultitrackPlayback::set_stop_at_end` in `clausters_editing`, the end taken
  from `Multitrack::end` on every `sync` and the return from the position
  cursor `cue` and `stop` already carry, sent as the transport's end mark only
  when it moves -- bound in C and wasm and exposed as `Playback.stop_at_end` /
  `Playback.stopAtEnd` in both clients. *(Replaced 2026-09-29 by
  `MultitrackPlayback::set_end` and `Playback.end`, three ways -- open, the
  contents, an end marker -- shared with the notes editor: "Where a pass
  ends", Found by use.)*

  **Decided for the standalone host** *(the user, 2026-09-24)*: the switch is
  reached with **a key**, and it is **saved in the session**. The
  infrastructure is here (the crate's switch), so the implementation waits for
  the applications' window chrome in standalone — both in "Future
  directions". Still open: whether a selection in the multitrack plays once as
  the audio editor's does.

  **Acceptance:** in the audio editor, a pass with no loop stops at the take's
  end and the play cursor stands on the position cursor; a selection stops at
  its end; with `L` on, both loop; the monitor holds no reader after the stop.
  In the multitrack with the setting on, playback stops at the last clip's end.
  Both clients and the standalone host, and the example names `L`.

- ⬜ **X9 - The multitrack editor, continued.** *(Opened 2026-10-01 by the
  user, to hold what waits for the multitrack's development to resume: the
  clone "is to be postponed until the multitrack's development continues, in a
  nested X milestone".)* The multitrack editor's milestones so far are the
  document's (`crates/clausters-document/PLAN.md`, `O25`-`O33`) and this
  crate's `X8`; what is gathered here is taken up when that work starts again,
  each part opening on its own decision.

  - ⬜ **X9.1 - A clone: a new sequence made from a clip, or from a segment of
    one.** *(Moved here 2026-10-01 from `clients/python/PLAN.md`, Future
    directions, where it was written; the decision it waits on is
    `crates/clausters-document/PLAN.md`'s `O21`(a) -- whether a region is one
    object or two, the slot and what fills it -- since if it is two, swapping
    what fills a slot while keeping the slot is a copy by construction.)*
    *(named 2026-09-03 by the user, reading the window/copy question above: "create a new sequence from a clip or a segment of a cloned clip; there, yes, the new clip's contents would be a copy of the data in another structure")*. Today the arrangement has one way of making a second thing out
    of a first, and it is a **window**: a split, a trim and a join all refer, and
    nothing is copied. The verb that is missing is the other one, and it is a
    **deliberate act rather than a side effect** -- take this clip, or this stretch
    of it, and give me its contents as **a structure of their own**: a new
    timeline of notes, a new take of samples, independent from that moment on.

    It is worth having on its own terms. A window is right for a cut, and wrong
    for "I want to develop this phrase without touching the one it came from" --
    which today can only be done by writing the timeline out in a script. It is
    also the verb whose absence makes a split *feel* like it should copy, so
    naming it separates the two questions instead of letting one answer both.

    **And it is a candidate answer to the entry above** ("A window onto notes is a
    window while the session lasts and a copy once it is written"): if a split of
    notes *cloned* rather than windowed, each half would hold its own timeline
    with its own node ids, nothing would collide, and the crate would need no
    change at all. What that costs is exactly what the windows buy -- the cut
    would stop hiding and start deleting, so dragging a half's edge back out would
    bring back nothing, and a join would no longer be the inverse of a split but a
    merge of two independent copies. The two are therefore read together, and the
    decision is one decision:

    - **windows all the way** -- the crate learns to let a segment name a node,
      the split stays reversible, and the clone is added beside it as its own
      verb;
    - **clone for notes** -- the split over notes copies, the crate is untouched,
      and the reversibility a take has is not a thing a phrase has;
    - **both, with the window as the default** -- which is what a DAW's "make
      unique" does to a shared clip, and is probably where this lands, but it is
      written here as an option rather than chosen.

    Whatever it is, the *verb* belongs in the vocabulary in one shape for every
    contents, like the others: a clone of a stretch of samples is a bounce of that
    window into a new take, which is the same act one unit over.

    *Re-read 2026-09-14: still missing, in today's terms.* A piece is regions
    windowing sources, and a join mints a source made of segments; every verb
    refers and none copies. The clone is still the other verb — consolidate a
    region, or a stretch of one, into a source of its own (a bounce, for samples;
    a copied timeline, for notes) — and the choice it names between windows and
    copies is now a choice about sources rather than about `form`'s tree.

- ✅ **X12 - Audio visualization layers from the View menu.** Opened 2026-10-16. Move the signal stack vocabulary, object form and axis-domain validation to `clausters_document::view::layers`; host and applications share it. Keep host forward-compatible parsing and validate authored stacks strictly. Add `show_layer`, `hide_layer`, `solo_layer`, `layer_alpha`, `view_wave`, `view_spectrogram` and `view_both` to the existing JSON call door. Both clients apply the returned `Outcome`; the existing `layers` setter follows that same path. View menu presets choose waveform, spectrogram and both, using box coordinates for amplitude over frequency. Acceptance: application verb and menu-event tests, client tests, paired example capture sequence, clean formatting/clippy, web build/tests and docs. No new wire prop or exported symbol. The editable-body container and envelopes remain separate work under O24 and the GUI Future-directions entries.

- ✅ **X13 - The audio pane owns the axis and routes its bodies.** Opened 2026-10-16; the user approved the `pane` widget. Reuse `EditorProps`, timeline navigation and `host::layers` with existing `axes`, `link`, `layer` and `hidden` props. The pane owns one horizontal ruler, time selection and playhead; signal and curve bodies share its window and only the active visible body receives edits. Keep visual layers inside the take. Add the application's `layer` verb, View menu body selection and both clients' property. Acceptance: routing and hidden-body regressions, shared navigation tests, paired example captures, native/browser host builds, clippy and docs. No new OSC command or exported symbol.

- ✅ **X14 - Gain envelope over an audio take.** The take holds the region's existing `Automation<Second>` alongside its parts. Project a curve body through the shared points intake and SetAutomation intent; edit and apply share the existing Editing undo order. View -> Gain envelope selects the body; Edit -> Apply gain envelope copies the take and chains existing `/buffer_gain` shaped segments, resetting the curve to unity in the same history entry. Both clients expose the same verbs through existing JSON doors. Acceptance: model/history, gesture/verb, client and server-render signal tests; paired example captures and docs. No protocol or ABI addition. Preview remains separate work. The user runs the full feature matrix.

- ✅ **X35 - The roll in notation mode.** *(Opened 2026-11-08 by the user,
  while settling how a roll and a page relate. Done 2026-11-09: the steps'
  notes below; the conversion's dialog in the window followed the same day,
  from Found by use, "The roll's conversion asks nothing in its window".)* A roll edits a sequence in
  one of two modes, which are the roll's and not the sequence's
  (`docs/history/plans/document.md`, "The notation mode: a sequence that is
  written, not only played"). In **MIDI** it is the roll it is today: the
  events as MIDI says them, 1.0, 2.0 or MPE, with their lanes and per-note
  curves, and nothing of how a page writes them. In **notation** it is
  a view of the notation: it shows a staff or a system of staves, a note
  belongs to a staff and a voice, its length is a written value, and the
  articulations, ties, slurs and pedal written on it are what its events
  sound. How a polyphony is written (in one voice with ties, or in voices) is
  the part's, and the roll offers it as a choice that changes no sound.
  **Needs** `O35` from the third step on, `O37` from the fourth and `O36`
  for the sixth, all three shipped; the conversion of a performance into notation runs the
  module planned in `crates/clausters-notate/PLAN.md`.
  - ✅ **X35.1 - Barlines on the ruler, in both modes.** *(Done
    2026-11-09: `notes::bars` answers the page's bars as runs, `beat length
    number`, from `notation.grid` or the reading's meter, none where the
    sequence states neither; the x axis' `bars` prop, which the beats ruler
    counts and numbers as a page does (an anacrusis is bar 0) and the
    `notes` element bars its plane with.)* The projection
    (`clausters_editing::notes::Projection`) gains the bars of the sequence's
    grid (its meters by measure, an irregular bar, an anacrusis) and the host's
    `notes` element draws them on the ruler and the plane. This is the meter
    half of the Future direction "A roll may need its tempo and its barlines as
    parameters"; the tempo half stays there.
  - ✅ **X35.2 - The mode as state and as verbs.** *(Done 2026-11-09: `notes::Editing.mode`, the `notes` scope's `midi_mode` and `notation_mode`; entering notation over a sequence `written_as_notation` says is not converts it in one entry.)* The mode is the window's
    state, as snap is: the sequence holds none and switching writes nothing.
    `notation_mode` and `midi_mode` are verbs of the window
    (`clausters_editing::verbs`, `docs/verbs.md`); entering notation over a
    sequence written as no notation runs the conversion of `X35.7`. The rule
    goes in `docs/app-behavior.md`.
  - ✅ **X35.3 - A staff or a system.** *(Done 2026-11-09: `Editing.scope` and `Editing.voice`, `show_system`, `show_part`, `show_staff`, `staff_up`, `staff_down`, `voice_1` to `voice_4`; the projection's `voices`, `dimmed` and `labels`; the host tints a voice past a staff's first, veils one not edited and takes no note of it, and its hover names the staff and voice.)* The view holds what it shows (a part, a
    staff, or the whole system) and the voice being edited (a staff and a
    voice); both are the window's state, not the document's. The notes are
    coloured by voice (the projection gains each note's voice beside its id),
    a note of another voice is dimmed and not taken by a press, and the hover
    names the staff and the voice. The vertical axis stays the pitch.
  - ✅ **X35.4 - Editing by the rules of notation.** *(Done 2026-11-09: `notes::notation`, behind the editing crate's new `notation` feature: onsets on the division or a tuplet, lengths on written values, the editing voice's staff and voice, pitches spelled by the key, a velocity written as the dynamic it is nearest, overlaps refused in a voice but as a chord and kept with ties, and the performance derived in the same `Restore`.)* Behind the `notation`
    feature: an onset lands on the reading's division and its tuplets, a
    length on a written value (plain, dotted, a tuplet's), and a value across a
    barline stays whole, one event, which the page writes with ties. An edit writes `at`,
    `value`, `dur`, the editing voice's `staff` and `voice`, and `pitches`
    spelled in the key, and never `sustain`, which is derived (`O37`). In a
    part written in voices, two notes of one voice that overlap are a chord
    when they start and end together and are refused with the reason
    otherwise; in a part written with ties they are kept. Nothing is refused
    for what the instrument cannot play: that is the model of instruments'
    (`crates/clausters-document/PLAN.md`, Future directions), not planned.
  - ✅ **X35.5 - The written length and the sounding one, together.** *(Done 2026-11-09: a note drawn as its `dur`, the projection's `held` drawn inside it.)* A note
    is drawn as long as it is written, with what it sounds inside it, so a
    staccato or a slurred note is seen as it is heard.
  - ✅ **X35.6 - Articulations on a selection.** *(Done 2026-11-09: `slur`, `slur_join`, `tie`, `staccato`, `pedal`, element commands of the roll over its selection, written into the event keys and the section's spanners and heard through `realize`; a tie makes two notes of one pitch that touch one event.)* Slur, tie, staccato and
    pedal over the selected notes are page edits, the score editor's own
    operations (`clausters_core::notation::edit`, `ops`), and are heard at
    once through `O37`'s derived performance. A slur is drawn joined or
    attacked as `X36` says.
  - ✅ **X35.7 - The conversion, one intent.** *(Done 2026-11-09: the document's `ToNotation` and the sequence's `notated` door, `clausters_document::events::conversion`; the window asks the meter, the shortest value and the writing in its dialog, `notes::dialogs`.)* Going to MIDI converts
    nothing: the events already hold what sounds (`O37`). Going to notation
    over a sequence written as no notation runs the module of
    `crates/clausters-notate/PLAN.md`, first as its trivial pipeline (today's
    grid reading, with a meter, a division and a writing given in a dialog).
    The events and the section change in one undo step.
    **An edit in MIDI mode to a note that has notation keys drops the ones it
    contradicts** (a new length drops the written `value`), so the page reads
    the performance there and keeps the rest as written: the two modes edit
    different structures, and the notation mode is the roll of a page
    *(decided by the user, 2026-11-09)*. **The conversion changes the
    sequence in place, with undo, and "into a copy" is offered beside it**
    *(decided by the user, 2026-11-09)*.
  - ✅ **X35.8 - How a polyphony is written, from the roll and the page.** *(Done 2026-11-09: `write_voices` and `write_ties`, one `SetParts`.)* One
    verb sets the part's writing (`SetParts`); the roll recolours its voices
    and the page is written again, and nothing sounds different.
  - ✅ **X35.9 - Both clients.** *(Done 2026-11-09: `NotesEditor.mode`, `scope`, `voice`, `writing`, `to_notation`, `to_midi` and the five marks, `EventSequence.to_notation` and `notated`; `editors/edit_notes` and `edit-notes.html` gain `notation`.)* The notes editor's mode, the part, staff and
    voice it shows, and the conversions, in Python and on the web, with the
    sequence's `mode` and `parts`; the example of the notes editor in both
    languages gains a sequence in notation mode.
  - ✅ **X35.10 - Tests.** *(Done 2026-11-09: the editing crate's rules per mode and the two-staff piano read back as its page, the notes editor's verbs, both clients' editor and sequence tests, and every earlier roll test unchanged as the guard of MIDI mode.)* The intake's rules per mode in
    `clausters-editing`, the window's verbs, both clients' notes editor tests,
    and a guard that the roll in MIDI mode edits, draws and plays a sequence
    exactly as before.
  - **In notation mode the velocity is the dynamics'**, and the roll edits it
    as one: its lane shows each note's dynamic (`p`, `mf`, `f`) instead of a
    number, and an edit writes the dynamic mark, from which the level is
    derived (`O37`) *(decided by the user, 2026-11-08)*.
  - **Acceptance:** a piano part on two staves edited in the roll in notation
    mode is the same page in the score editor with no further reading; a slur
    or a staccato drawn on the page is heard and seen on the roll at once; a
    sequence written as notation, edited in MIDI mode only where it is not
    contradicted, gives the same page back in notation mode.

- ✅ **X36 - The roll's editing options and operations: monophonic or
  polyphonic, joins and slurs.** *(Opened 2026-11-08 by the user. Done
  2026-11-09: the `monophonic` switch (M), `notes::monophonic`, `join` over a
  line and `unjoin` (Shift+J) through the roll's selection, a join drawn as
  a link, a slur joined where the roll edits monophonically and `slur_join`
  to turn it; both clients' `monophonic` and `unjoin`, and a voice from a
  pattern opened and closed unchanged.)* They are
  defined once for the roll and work in both modes, whose own rule is that the
  roll's logic agrees with the page and with the MIDI standards. Monophonic or
  polyphonic is an **option of editing**, like snap: it decides what a gesture
  does, never what the data mean or how they sound, and the document does not
  hold it. The roll is independent of what wrote its events: a voice rendered
  from a pattern keeps the event logic it was written with, because the roll
  edits keys and never asks where they came from. **Needs** `O36` (joins,
  the slur's `join`, the intents `Join` and `Unjoin`).
  - ✅ **X36.1 - Monophonic or polyphonic, as an option.** A toggle of the
    roll's window (`monophonic`, beside `snap` in `clausters_editing::verbs`,
    `docs/verbs.md`), the window's state like snap, polyphonic when off. It
    writes nothing and has no undo.
  - ✅ **X36.2 - The gesture wins over the note it covers, when editing
    monophonically.** The option keeps one note at a time in the line edited,
    so a gesture never leaves two overlapping: a note lengthened over the next one shortens it from its
    start (its onset moves to the new end, its end stays), and removes it
    when it covers it whole; a note drawn or moved over another shortens the
    earlier one to its onset and the later one from its start in the same
    way. Every note it changes or removes goes in the gesture's intent, so one
    undo gives them all back. A length that reaches the next note does not
    join them. Edited polyphonically, notes overlap and nothing is shortened.
  - ✅ **X36.3 - Join and unjoin.** The window's `join` verb (`J`) joins the
    selected notes of one line, each into the next, and a new `unjoin` verb
    takes the joins away (`O36`'s `Join` and `Unjoin`); where the line is
    written as notation its slurs follow. A join is drawn on the roll as a link between the two notes.
  - ✅ **X36.4 - The slur's join is a choice of whoever draws it.** In
    notation mode a slur is drawn joined (one line, no new attack) or attacked
    (each note attacked, phrased legato); the default follows the editing
    option (joined when monophonic, attacked when polyphonic) and the slur's
    `join` toggles it after.
  - ✅ **X36.5 - Both clients and tests.** The notes editor's monophonic
    option and its `join` and `unjoin`, in Python and on the web; the
    intake's rules per option in `clausters-editing`; a guard that editing
    polyphonically is exactly as before, and that a voice rendered from a
    pattern plays the same after it is opened and saved and gains no tie or
    slur. The rule of X36.2 goes in
    `docs/app-behavior.md`.
  - **Acceptance:** editing monophonically, lengthening a note over the next
    shortens it and one undo restores both; a joined note is heard with no new
    attack and a lengthened one is not joined; a slur drawn attacked is heard
    with every note attacked.

- ✅ **X37 - The roll's verbs, per case.** *(Opened 2026-11-10 by the user, and done the same day;
  from the Future directions entry "The roll as an editor of everything a
  sequence holds", whose principles hold for this milestone and the five
  after it.)* Every action of the roll is a verb of the one table, defined
  for each of its four cases (MIDI or notation, monophonic or polyphonic),
  and what a verb does to an event is the document's or the editing
  crate's, never the drawn note's. Carries items 1 and 2 of "The roll's two
  modes are not yet an editor a hand can trust", in Found by use.
  - ✅ **X37.1 - A split is the document's.** *(Done 2026-11-10: `clausters_document::events::split`, the roll's `split` report `at id...`, `EventSequence.split` in both clients.)* `EventsIntent::Split`: each
    named event that sounds across the beat becomes two, the second a new
    event with the first's keys, each of its curves cut at the point (the
    value there written on both sides), its joins out of it going out of the
    second half; in notation mode the written values of both halves read
    again. The roll sends the selection and the cursor to its owner, which
    asks the document, as `join` already does; a roll with no owner that
    speaks the joins keeps cutting its own notes.
  - ✅ **X37.2 - Transposition.** *(Done 2026-11-10: `step_up`, `step_down`, `octave_up` and `octave_down` in the notes scope, `notes::TRANSPOSITIONS`, and the four named members in both clients.)* A semitone and an octave up and down over
    the selection, the whole roll when nothing is selected; in notation mode
    a step of the key, respelled by the core (`crates/clausters-server/PLAN.md`, Future
    directions, "A pitch spelled by a key, and moved by a step of it"). One
    intent, one undo.
  - ✅ **X37.3 - Selection by data.** *(Done 2026-11-10: `select_pitch`, `select_channel`, `select_voice`, `select_staff`, answered by `notes::select_like` as a correction of the roll's `selected`; the host reads a window's marks after the application's turns before the question, `ToApp::After`.)* By pitch, by channel, by voice or by
    staff, filters of the editing crate both clients call, as verbs over
    the selection.
  - ✅ **X37.4 - Erase and resize by the hand.** *(Done 2026-11-10: a Ctrl drag from a note, `Drag::Erase`; an edge of a selected note, `boxes::resize_block`.)* A drag that erases what it
    crosses, and the whole selection resized by one note's edge.
  - ✅ **X37.5 - The table.** *(Done 2026-11-10: "The roll's verbs, case by case" in `docs/app-behavior.md`, every test it names checked to exist; the review made `staff_up` and `staff_down` refuse past the edge, and added the tests the notation verbs and the split in either mode lacked.)* The verbs per case in `docs/app-behavior.md`,
    a test per rule, and the review of the verbs `X35` and `X36` added.
  - ✅ **X37.6 - Both clients and tests.** *(Done 2026-11-10, with each step; the notes editor example's `rework` splits and transposes from the script.)* The notes editor's new verbs in
    Python and on the web, and the document's split in both clients'
    `EventSequence`.
  - **Acceptance:** a note with a bend and a staccato split in two keeps
    both on both halves and one undo gives it back whole; an octave up over
    a chord written in notation mode is respelled where the key says; every
    row of the table has its test.

- ✅ **X38 - The roll's panels.** *(Done 2026-11-10: `notes::panel`, shown by the `events_panel` switch (the window drawn again); the roll tells its marks (`tell_marks`, `"marked"`) and a client's `select` is told to the owner too; a value typed is the roll's own `notes` report with that value; both clients' `events_panel`. The choice of what a lane and a note draw is `X39`'s, where the lanes are.)* The event list and the inspector, sections
  of `crate::panels` beside the plane, shown or hidden as the audio editor's
  spectrogram settings are, and the choice of what a lane and a note draw
  made there, never in a dialog. The list is a `table` of the events (the
  time in bar:beat, the kind, the pitch, the length, the velocity, the
  channel, and the written keys in notation mode; a curve as a tree of its
  points); the inspector, the selection's data, a value that differs
  between the selected notes shown as such. Both follow the roll's
  selection both ways, and an edit in either is an intent of the document,
  with its history. Carries item 10 of the Found by use entry above.
  **Acceptance:** a velocity typed in the inspector over three selected
  notes is one undo; a row chosen in the list selects its note in the roll
  and the roll's selection chooses its rows.

- ✅ **X39 - The roll's lanes.** *(Done 2026-11-10: the roll's `lane`, one lane shown at a time with its value ruler, chosen by a `choice` in its `tabs` view the notes editor composes under the roll (`LANES`); the velocities a lane of bars again, dragged alone or as the selection and drawn as a ramp, the voice edited alone in notation mode; `clausters_editing::notes::lanes`, the curve verbs (`curve_cc1`, `curve_cc11`, `curve_bend`, `curve_pressure`, `note_bend`, `note_pressure`, `note_timbre`, `curve_remove`), the document refusing what the format cannot say -- under MPE a channel now says its controllers alone; both clients' `lane`, `add_curve`, `add_note_curve`, `remove_curve`. Showing one channel's velocities in MIDI mode is not done: the roll chooses no channel yet.)* The curves that stand apart from the notes
  (a channel's, the spanners) as the stack of a tab view whose tabs are
  their labels, one lane shown at a time with its value ruler, the height a
  lane needs in place of the fixed `CURVE_H`. Velocity in a lane of bars
  again, one per note at its start, dragged one by one or as the selection,
  a drag across the lane a ramp, showing only the voice or channel chosen;
  the decision of 2026-09-27 in `docs/decisions.md` is corrected with it. A
  curve is added or cleared among the targets the sequence's format allows,
  as the Future directions entry lists them.
  **Acceptance:** under MPE a note's CC74 is added and drawn and a channel
  pitch bend refused; a ramp across the velocity lane is one undo.

- ✅ **X40 - What is under the pointer.** *(Done 2026-11-10, before `X39`, which it does not need: `Element::reading`, drawn at the status band's right end; the roll's corner readout moved there, and the notation mode's `spelled` list says how each note is written. The tooltip waits on `crates/clausters-gui/PLAN.md`.)* The note's name, MIDI number,
  velocity and channel, and in notation mode its written value, spelling,
  dynamic and marks, on the status band as a reading of the host's beside
  its history; a tooltip later, once the host has one
  (`crates/clausters-gui/PLAN.md`).
  **Acceptance:** hovering a note names it on the band and moving off it
  clears it, with nothing added to the history.

- ✅ **X41 - The continuous pitch line.** *(Done 2026-11-10: `clausters_document::events::sounding::pitch_runs`, the sequence's `pitchline` door and `EventSequence.pitch_line` in both clients; the roll's `lines` prop, drawn over the boxes in place of the joins' links; the notes editor example's `legato` and `line`. Two joined notes with a gap between them are joined straight across it, as the links were.)* The pitch that sounds over time (a
  note's, its own bend and, under MIDI 1.0, the channel's bend over the
  note that sounds), a function of the document the score editor can read
  too (`crates/clausters-document/PLAN.md`, Future directions, "The pitch a
  sequence sounds over time"), drawn over the boxes, joining a line's boxes where they are joined
  and cut where they are not. It replaces the straight links joins are
  drawn with; a channel's bend stays its lane, and both can be seen.
  **Acceptance:** two joined notes with a bend draw one continuous line
  that follows the bend, and an unjoined third starts a new one.

- ✅ **X42 - The page in the roll.** *(Done 2026-11-10: `tenuto`, `accent`, `marcato`, `breath` and `dynamic_pp` to `dynamic_none` in the notes scope, a breath read and written as the event's `breath` key; the roll draws a note's marks with the engraver's outlines, which the application asks of the engraver it holds only once a roll first shows a page (`Editing::engrave_marks_with`), and as the palette's text without one; `color_voice`, `color_staff`, `color_part`; both clients' members and the notes editor example's `phrase`. Slurs still wait on the drawing.)* The marks a page writes on a note
  (tenuto, accent, marcato and the breath, which takes length from a note
  before the next attack, beside staccato) and the dynamics, as verbs; drawn
  in notation mode with the SMuFL outlines the page already sends, over a
  box, the breath at its end and a dynamic as its glyph; colour by voice,
  staff or part. No ties, since a box runs across a barline. Slurs wait on
  a drawing shown to the user before anything is decided.
  **Acceptance:** an accent and a breath written in the roll are the score
  editor's page at once, and a breath is heard as the shortened note.

- ✅ **X43 - The roll's display panel.** *(Opened 2026-11-10 by the user,
  after the drawing of slurs was shown as four sketches over a roll: all
  four are kept, and the choice is the reader's. Done the same day:
  `notes::display`, the `display_settings` switch in the View menu, the
  document's `articulation::slurs` projected as the roll's `slurs` and
  drawn by `host::graphics::slurs`, a note's marks sent one by one and laid
  out by the host (`mark_layout`, `mark_place`); in both clients a switch
  like the events panel's -- `display_panel`, `displayPanel()` and
  `setDisplayPanel()` -- beside `display` and `set_display`; the notes
  editor example pair's `drawn`. A lane's switch is one of sixteen slots
  composed when the panel is shown, so a curve added while it is up gets
  its switch when the panel is shown again.)* How the roll draws what
  a sequence holds beyond its boxes is chosen in a panel of
  `crate::panels` beside the plane, as the audio editor's spectrogram
  settings are: the principle is the same, so the settings are view state
  held by the window (outside the history), a verb shows and hides the
  panel, and both clients read and set them. Giving each graphical element
  a reference drawing and a switch is what later work on them starts from.
  - ✅ **X43.1 - The settings and the panel.** `notes::display`: a
    `Display` of five sections, its panel (a section each, folded and
    unfolded whole) and the report of each widget read as a request:
    1. **Slurs**: not drawn, or one of four drawings -- an arc over the
       notes from the first box to the last, as a page writes it; the same
       arc dashed where the slur is attacked; a phrasing bracket over the
       highest box; a faint band behind the slur's notes, over its time and
       its register. An arc by default.
    2. **Articulation glyphs**: not drawn, or drawn stacked at a note's
       start or in a row along its length, inside its box or just above it.
       In a row above the box by default, which is the drawing of `X42`. A
       breath stays at the note's end and a dynamic under it.
    3. **The pitch line between boxes** (`X41`): shown or not.
    4. **The notes' own curves**, drawn against their boxes: shown or not.
    5. **The lanes offered as tabs** under the roll: each of the channel's
       curves and the velocity, shown or not; a lane taken off the tabs is
       not drawn.
    The first two are marks of a page and draw in notation mode alone; in
    MIDI mode their widgets are there and disabled. The others hold in both
    modes.
  - ✅ **X43.2 - The slurs on the roll.** The section's slurs projected as
    pairs of the roll's notes with whether each is joined (`slurs`), and
    the host drawing them as the setting says (`slur_style`), over the
    boxes, cut at the grid.
  - ✅ **X43.3 - The marks' layouts.** A note's marks reach the host one by
    one, and the host lays them out as the setting says (`mark_layout`,
    `mark_place`), at the size `X42` draws them.
  - ✅ **X43.4 - The verb and both clients.** `display_settings` in the
    notes scope and the View menu; `NotesEditor.display`, `set_display`,
    `show_display_settings` and `hide_display_settings` in Python, and
    `display()`, `setDisplay()`, `showDisplaySettings()` and
    `hideDisplaySettings()` on the web; the notes editor example pair's
    `display` step; the books.
  - **Acceptance:** a roll in notation mode over a phrase with a joined and
    an attacked slur draws each of the four drawings, and none; marks drawn
    stacked, in a row, inside and above; the pitch line, the notes' curves
    and a lane hidden from the panel and from a client alike, a box's roll
    included, with nothing entered in the history.

- ✅ **X44 - The roll's file: the format is the file's.** *(Done
  2026-11-11. Opened
  2026-11-10 by the user's decision on Future directions, "What a sequence
  is, as a thing that is edited, and what a change of representation
  keeps", the second way; `docs/decisions.md`, "A file says which
  application it belongs to, and the format is the file's".)* A sequence is
  edited **as a file of one format**: MIDI 1.0, MPE, MIDI 2.0, or notation
  (an MEI file, or a MusicXML or ABC one read into it). The roll edits it in
  the one mode that format allows, and nothing the roll does changes the
  format: going to another is a **conversion into a new document**, opened
  in a window of its own, with the original untouched. That replaces `X35`'s
  two modes as a window's switch and `X35.7`'s conversion in place
  (decided 2026-11-09 and reversed by this decision), and it is why no
  switch can lose what one format holds and the other does not. The steps:
  - ✅ **X44.1 - The format, the sequence's.** *(Done 2026-11-11:
    `clausters_document::events::format`, `EventSequence::format`, the
    sequence door's `format`.)* `EventSequence::format`
    answers `Format`: `Notation` when the sequence is written as notation
    (`written_as_notation`), else the MIDI spec it is written for, or
    `Events` for a sequence that states none (a client's, for the server,
    where every curve is legal). It is read from what the sequence holds, so
    there is one source of it; both clients' `EventSequence.format` answers
    `"notation"`, `"1.0"`, `"mpe"`, `"2.0"` or `"events"`.
  - ✅ **X44.2 - The conversions, each a copy.** *(Done 2026-11-11:
    `EventSequence::as_midi`, the door's `asmidi`, both clients' `as_midi` /
    `asMidi`.)* `notated` (the page,
    which exists) and `as_midi(spec)`, new: the sequence as its performance
    -- every notation key of its events (`clausters_core::event::notation`)
    and its `notation` section left out, what sounds kept -- written for
    `spec` and refused with the reason when a curve it holds has no
    spelling there, as `set_midi` refuses. Neither changes the sequence;
    both clients bind both.
  - ✅ **X44.3 - The roll's mode is its format's.** *(Done 2026-11-11:
    `clausters_editing::notes::Mode::of`, the editor's `editing_over`; the
    notes scope's `convert_notation`, `convert_midi1`, `convert_mpe`,
    `convert_midi2` in the File menu; the editor's `converted` outcome, the
    coordinator's `converted` effect and the host's `FromApp::Converted`,
    which opens the copy apart.)* The roll is in notation
    mode exactly when its sequence's format is notation, read again after
    every change of what it holds; `midi_mode` and `notation_mode` leave the
    notes scope, and so does entering notation by converting in place. In
    their place the window's conversions: *Convert to notation...* (the
    dialog `X35.7` added, its OK now making the copy), *Convert to MIDI
    1.0*, *to MPE* and *to MIDI 2.0*, each opening a new roll over the copy,
    untitled, whose first save asks where. A conversion to the format the
    sequence already has is refused with the reason. `EventsIntent::ToNotation`
    stays the document's, for a client that converts its own sequence in
    place on purpose (`EventSequence.to_notation`), and no window uses it.
  - ✅ **X44.4 - The roll's file.** *(Done 2026-11-11: the score editor's
    file runtime made one for both, `crate::file` with `FileWindow` and
    its runs in `editing::file_runs`, the score's `operations` module gone
    into it; `notes::file` reads and writes a roll's file by its format and
    holds the MIDI writer the host had; the application's engraver reading
    handed in as `Editing::read_scores_with`; `Step::Store` carries bytes.)* A roll the host owns has a file: a path
    or none, what its sequence was when it was saved, the unsaved mark on
    its title and the question before a close or a change of file, through
    `crate::closing` as every application does. Its File menu is New (an
    empty MIDI 1.0 sequence), Open..., Save, Save as..., Close file and
    Close; Open reads a Standard MIDI File or a MIDI 2.0 Clip File by its
    header and any other file as a score, through the engraver the
    application holds (handed in as the marks' outlines are, since the
    applications crate links no engraver), and a file another window holds
    brings that window forward. Save writes what the format is: MEI for
    notation, a Standard MIDI File for MIDI 1.0 and MPE, a Clip File for
    MIDI 2.0 -- the score editor's writers, moved here so that both
    applications call one (the host's `midi_file`, the reader `--roll` used).
    A store carries bytes, since a MIDI file is not text. A roll over a
    client's sequence or a box's has no file of its own: its File menu is
    Close, as now, and its conversions still open new windows.
  - ✅ **X44.5 - `--roll` opens the application's file.** *(Done
    2026-11-11: `Host::open_roll_file(path, save_to)`, read by
    `notes::file::read`; the host's own reader is gone.)* The flag opens the
    window over its file through the same Open, and Save writes to
    `--save-to`, asking where without it, as `--score` does.
  - ✅ **X44.6 - Both clients.** *(Done 2026-11-11, with `X44.3`: the
    example pair `editors/edit_notes` and `edit-notes.html` open the copy
    with no mode set.)* `NotesEditor.mode` is read only;
    `to_notation(...)` and `to_midi(spec)` answer the converted copy and
    change nothing (the `copy` argument goes); `EventSequence.format` and
    `as_midi`. The examples that set a roll's mode open a sequence written
    as notation instead.
  - ✅ **X44.7 - Tests and documents.** *(Done 2026-11-11: the format and
    the copies in the document crate, the roll's file and its conversions
    in the applications crate, a MIDI file and an ABC score opened by the
    host and saved, the page reopened as MEI; `docs/app-behavior.md`,
    `docs/verbs.md`, `docs/cli.md`, `docs/architecture.md`, both books.)* The format and the copies in the
    document crate; the roll's mode after an open, an undo and a
    conversion, the conversions' windows, the file's save, open and close
    in the applications crate and the host; both clients. The rule goes in
    `docs/app-behavior.md`, the verbs in `docs/verbs.md`, the flag in
    `docs/cli.md`, the roll's chapter in both books.
  - **Acceptance:** a MIDI file opened with `--roll` is edited in MIDI mode
    and saved as a MIDI file; *Convert to notation...* opens a second
    window in notation mode over the copy while the first still holds the
    performance unchanged, joins included; the copy saved is an MEI file
    that `--roll` and `--score` open again; no verb of the roll changes the
    format of the sequence it edits.

- ✅ **X45 - Importing audio and MIDI files into the multitrack.** *(Opened
  2026-12-03 by the user: the multitrack needs verbs and menu entries to
  import audio and MIDI files. Decided with the user the same day: a MIDI
  file is referenced as a source, which is
  `crates/clausters-document/PLAN.md` `O38`, needed by the MIDI half; an
  audio file is referenced where it is, with a choice to copy it into the
  session's folder. The rest follows how the field does it, read in three
  reference manuals. Done 2026-12-03: `clausters_apps::multitrack::import`
  prepares, `clausters_document::multitrack::import::place` places,
  `editing::multitrack_imports` runs it as one operation of the window's
  session; the example pair is `examples/editors/import_multitrack.py` and
  `import-multitrack.html`.)* Today a file reaches a multitrack only through a
  client (`Source.file` and `Regions.add`) or a paste from another window:
  the window itself has no way to bring one in.
  - **Two verbs, in a submenu of File.** `import_audio`, *Audio file...*
    (`Ctrl+Shift+I`), and `import_midi`, *MIDI file...*, in the multitrack's
    scope of the verb table, under File > Import after Open and the recent
    files. Two and not one, because what each asks before the act differs
    (the copy for samples, the tracks and the tempo map for a MIDI file);
    both are reached as `editor.verb(name)` and as named members of both
    clients: `MultitrackEditor.import_audio(paths, ...)` and
    `import_midi(paths, ...)`, `importAudio` and `importMidi` on the web,
    whose arguments are the options below, so a script imports with no
    dialog and the window asks through its forms. `docs/verbs.md` gains the
    two rows.
  - **The window asks in two steps.** The host's chooser (`file_dialog` in
    `open` mode, `multiple`), with the kinds of file the engine reads (the
    audio containers the server decodes; `.mid`, `.midi` and the Clip
    File), and then an options form (`crate::forms`), each held closed
    beside the window's other dialogs. Cancel at either step changes nothing.
  - **Where it lands.** At the mark (the position cursor). The first file on
    the selected track (a track selected, or the track of the region a key is
    aimed at), on its active take lane, on top of what it overlaps; each
    further file on a new track below it, all starting at the mark, as a
    stack of stems lines up. With no track selected every file goes on a new
    track at the end. A new track is named after the file's stem (a MIDI
    track after its own name, when it has one). A region is as long as its
    source: a take's frames at its rate, a sequence's last event through its
    own tempo map.
  - **One entry.** An import is one entry of the multitrack's history, named
    after the verb, whatever it added (sources, tracks, regions, a tempo
    map): one undo takes it all back. The window keeps the takes an undone
    import made, so a redo finds them, and nothing deletes a file: a copy
    stays in `audio/`, and a sequence only an undone import minted is not
    written at the next save. **An import ends once what it placed is
    measured**, so a script's save right after it has no work to wait on.
  - **Audio: referenced, or copied.** The form's one option, *Copy into the
    session's folder*, off by default: off, the source names the file where
    it is, which the session never rewrites; on, the file is copied into the
    folder's `audio/` (numbered when the name is taken) and the source names
    the copy. A session with no folder yet (untitled) skips the form and
    references the files, its peaks measured into the window's working
    folder; asked to copy, or given a compressed file, it refuses, saying to
    save it first. Peaks are measured into the session's `peaks/` once, as
    for any take (`multitrack::sources`). A compressed file (a box reads its
    samples in place, which no compressed format allows) is decoded into a
    W64 in `audio/` instead, with its peaks. A take at another rate than the engine's plays as any take does;
    converting on import is not part of this milestone.
  - **MIDI: one box or a track per MIDI track, and its tempo map.** The form
    asks two things. *A track per MIDI track*, on by default for a file
    with more than one track that holds notes: each becomes a sequence of
    its own, held in the session until the next save writes it into
    `sequences/` (`O38`'s rule for a sequence with no file yet), since a
    source is a whole file; off, one box references the file as it is. *Use
    its tempo map in the multitrack*: on by default when the multitrack
    holds no region yet, off otherwise; a sequence plays through its own
    map either way (`notes_playback`), so the option changes the
    multitrack's grid and ruler, not what sounds.
  - **Both clients and the page** in the same change, the same calls in the
    same order; an example pair of its own imports two takes, a MIDI file
    and a copy from its script.

  **Acceptance:** from the window, *Audio file...* with three files and no
  track selected adds three tracks, each with a box at the mark, and one
  undo takes them all away; with a track selected the first lands there;
  the copy option writes into `audio/` and the session names the copy;
  *MIDI file...* over a type 1 file with three tracks of notes adds three
  tracks that sound, or one box with the option off, and the tempo option
  sets the multitrack's map only when asked; a save then writes what
  `O38` says; the same imports from both clients' members give the same
  session; the behavior the change did not touch (`docs/app-behavior.md`,
  "Checking a change") holds. Left out and written as Future directions:
  a file dropped on the window, and a list of the session's sources to
  place from.

- ✅ **X46 - The audio files an editor holds: a list, and an inspector.**
  *(Opened 2026-12-05 by the user: the multitrack has no list of the files
  it can place, and the audio editors none of a file's data -- its format,
  samples, channels, rate, metadata and the usual statistics. Decided with
  the user the same day: the multitrack's list is its sources, wherever the
  files are, the field's pool, and not the folder `audio/`; the two
  editors' lists are not one list, since they behave differently, but one
  view each derives its own from. It folds in the Future direction "A list
  of the session's sources to place from". Its drags are `G63`'s carry,
  `crates/clausters-gui/PLAN.md`. Done 2026-12-05: the statistics are
  `clausters_core::analysis::statistics`, the tags `formats::pcm::tags` and
  the decoder's; the list is `clausters_apps::file_list`, the inspector
  `clausters_apps::inspector`, the multitrack's list and its drop
  `multitrack::editor::sources_panel`, and a placement goes through the
  import's one `Editing::place`; the import form's choice is *They go: On
  the tracks, at the mark / In the sources only*; the example pair is
  `examples/editors/multitrack_sources.py` and `multitrack-sources.html`.)*
  - **One list view, two lists.** `crate::file_list` is a list of sound
    files as a `table`: a row per file with its name and its shape (the
    rate, the depth, the channels and the length, as the field's Info
    column says them), the selection, and the properties a list is derived
    with -- a mark column, the columns it shows, whether its rows give a
    carry. The audio editor's list of its open files becomes the first
    derived from it, behaving as it does (the playing mark, the focus
    following the selection); the multitrack's is the second.
  - **The multitrack's sources.** Every source of its table that is a take,
    in the order of the table, with how many regions read it (the pool's
    *Used*) and a mark for a file outside the multitrack's folder or
    missing. View > Sources shows the list left of the tracks, as the audio
    editor's stands left of its take. A double click opens the file in the
    audio editor. An import can add its files to the list without placing
    them (the import form's *Place on the tracks*, on by default, and the
    verbs' `place` argument), which is how the field keeps a file that is
    not on the timeline yet.
  - **Dragged onto the tracks.** A row, or the selected rows, is a carry
    of kind `"sources"`; the multitrack's plane takes it, drawing the box
    where it would land, and a drop places a region of each source at the
    second under the pointer (snapped as a box's move is), the first on the
    track under it and each further one on the track below, a new track
    where there is none: the rule `X45`'s import places by
    (`clausters_document::multitrack::import::place`), as one entry of the
    history. A carry of `"files"` from the project's tree is imported there
    the same way, through `X45`'s verbs with the drop's second and track.
  - **The inspector.** A section under the list (`crate::panels`, as the
    spectrogram's settings are), shared by both editors, shows the selected
    file: its name and path, the container and the sample format, the
    channels, the rate, the frames and the duration, the size on disk and
    the tags its decoder reads. **The statistics are asked for**, as the
    field's Statistics command is, because they read the whole file: an
    *Analyze* button runs over it as a measure does, with its progress,
    and shows per channel the minimum and maximum sample, the peak and the
    true peak, the DC offset and the average RMS, and for the file the
    integrated loudness, its range and the largest momentary and
    short-term loudness. Every number comes from the core
    (`clausters_core::analysis`), which gains a fold of these over a file
    read in blocks; nothing is computed in an application.
  - **Verbs and both clients.** `sources_panel` (the list shown or hidden),
    `place(sources, at, track)`, `file_info(source)` and
    `analyze(source)` on the multitrack; `file_info()` and `analyze()` on
    the audio editor, for the file in focus. Members of both clients, the
    same calls in the same order, and rows in `docs/verbs.md`.
  - **Acceptance:** the multitrack's list shows its takes with their use
    count; dragging two rows onto a track places two regions where they
    were dropped, one undo takes both; a file of the project's tree dropped
    on a track is imported there; the inspector of a WAV and of an MP3
    shows their formats, and *Analyze* gives the numbers the core's tests
    check against a sine of known level; the audio editor's list behaves
    as before; the behavior the change did not touch
    (`docs/app-behavior.md`, "Checking a change") holds.

- ✅ **X56 - Files dropped onto an application, surface by surface.**
  *(Opened 2026-12-06 by the user: a file dragged from the desktop is
  taken only by the multitrack's tracks. Decided with the user the same
  day, surface by surface, as below. The host's means are the archived
  "G65-G66: Drag and drop, what each surface takes",
  [`docs/history/plans/gui.md`](../../docs/history/plans/gui.md). Done
  2026-12-06: each surface declares what it takes from
  `kinds::takes`, and a drop reaches the application through one rule,
  `turn::Converse::dropped`, never stale; the roll's and the score's opens
  go to the host as `open_files`, which the multitrack's double click on a
  source became. The editor keeps *Import into* current by asking the host
  for its applications' windows again whenever the window in front
  changes, which is when a multitrack opens, closes or is left after a
  rename, since the host tells no client of a window it did not open.)* Each surface named here
  takes the files it lists and has one meaning; **nothing else in a
  window takes a drop**, with no default over the rest of it, because two
  applications read the same kinds and a default would have to guess
  which. Every meaning is a verb the applications already have (open,
  import, a change of the tree), so a drop is one more caller of it and
  the clients gain nothing a drop alone could do.
  - **Which application reads which file is said once**, in `crate::kinds`:
    the multitrack's own test of what it imports
    (`host::elements::multitrack::drop`) moves there, and the tree's
    actions and every surface below read their extensions from it.
  - **The code editor.** Over a file's text, the path is inserted at the
    pointer as plain text, relative to the project's folder for a file of
    the project and absolute for any other (`G65`). Over the tabs, or the
    pane shown while no tab is open, a file the editor opens as text is
    opened in a tab, where the gap was (`G66`); any other file is refused
    there. Over the project's tree a file from outside, of any kind (a
    sound file, MIDI, MEI, text), is **copied into the project**, into the
    folder under the pointer (`G65`): the tree never opens what is dropped
    on it.
  - **The project tree's menu opens a file in the other application that
    reads it.** A double click opens a file where `kinds::opens` says (a
    sound file in the audio editor, a score in the score editor, MIDI in
    the roll); the menu already has *Open in the Roll* for a score and
    *Open as Text*, and gains *Import into* for sound and MIDI files, a
    submenu that names each multitrack open by its document's name, and
    under them *New Multitrack*, which opens one with the file. The
    multitrack is the one chosen by name, never one guessed (the last in
    front may be closed, and several may be open), and the list is the
    one open when the menu opens: the editor keeps the action's entries
    current as multitrack windows open, close and are renamed. The
    import goes through the import's verbs (`X45`), at the mark. A
    submenu among a tree's actions is the host's menu as every menu
    has it (`docs/gui-protocol.md`, "Menus"), where the tree's actions
    are a flat list today.
  - **The audio editor.** Over the take, or over its list of open files,
    sound files are opened, each one more open file, the last one shown.
    Inserting a file at the pointer is not planned: a copy from one open
    file pasted into another does it.
  - **The multitrack.** Over the tracks, as `X46` placed them. Over its
    list of sources, sound files are **imported into the sources only**
    (the import's *In the sources only*, `X46`), never onto a track.
  - **The notes editor and the score editor.** Over the roll, the files it
    reads (`kinds::ROLLS`); over the symbolic score, the files it reads
    (`kinds::SCORES`): each is opened **in a window of its own**, the
    window it was dropped on left as it is.
  - **The books and the examples.** `docs/app-behavior.md` gains the rule
    (only the named surfaces take a drop, each with one meaning) and the
    list above; each application's example says what to drag where, in
    both clients' pairs.
  - **Acceptance:** for each surface, a file of each kind it takes is
    dropped from the desktop, natively and in a page, and does what is
    listed; a file of a kind it does not take is refused with the pointer
    saying so, and so is a drop on a toolbar, a transport or an inspector;
    a sound file dropped on the tree is copied into the folder under the
    pointer and opens in nothing; two windows of one application each take
    their own drop; the behavior the change did not touch
    (`docs/app-behavior.md`, "Checking a change") holds.

- ✅ **X57 - Each application kept as it was left.** *(Opened 2026-12-06
  by the user; the layers are decided in "Persist an application's
  multi-file workspace", archived in `docs/history/plans/apps.md`, the
  means are the host's `G67`-`G69`.)* Every
  application names the widgets whose state it keeps (`remember`) and with
  which layer; the multitrack writes its document's view in its file and
  reads it back; the audio editor, the roll and the score editor have
  theirs kept by the project, by path; the code editor's open files, the
  one on screen and the dock move from its settings to its entry of the
  project's layer, so each project opens as it was left. Acceptance: each
  application, zoomed and scrolled, its panels changed, closed and opened
  again in the same project finds them; another project finds its own.
  *(Done 2026-12-06: `chrome::remember` names a widget and its layer; a
  panel's sections and its column keep with the application (fold, width,
  scroll), the take and its spectrogram lane, the roll, the score's page
  and the multitrack's tracks with the document. Every editor's turn
  reads `"kept"` by one rule (`Converse::kept`): the multitrack writes it
  in its file's view (`MultitrackView::kept`, in both clients too), no
  edit, and hands it back as the window's `kept` when it opens the file;
  the others leave it to the project, which keeps it by path in the
  host's entry and lays it over the window drawn over that file. The code
  editor's files, the one on screen and its arrangement are its
  `Workspace`, the project's entry (`/gui_keep`) in a project and the
  settings outside one. Opening another project in a running editor
  closes them and opens that project's, as the entry of "Found by use",
  "Another project opened in a running editor keeps the code files open",
  records.)*

## Closed tracks

The tracks whose every milestone shipped are in [`docs/history/plans/apps.md`](../../docs/history/plans/apps.md),
moved there whole; the plan keeps what is open. The ticked entries of "Found by
use" and "Future directions" are at the end of the same file. The tracks are,
by their headings:

- The turn: an application's takes live on disk
- Application state and services
- The project: a work folder
- The multitrack editor, whole
- Folders and links: the multitrack's containment and grouping, defined
- Groups, selection and menus: the multitrack as one of a suite
- X75 — Markers on every time ruler
- An application's panels: a dock of its own
- Preferences: what each application starts with

## The second turn: an editing application holds its engine

*Opened 2026-10-23 by the user, after measuring a copy and paste pattern
that reaches hours.* Ten seconds copied and pasted five times make a minute;
that minute copied and pasted nine times makes ten; then ten minutes six
times, and so on. Measured in release on the editor and an offline server
over a 20 s file, each paste at the end:

| Copied | Pasted | Length | Parts | Worst paste, editor | Stitch to the server |
|---|---|---|---|---|---|
| 10 s | 5 | 1.2 min | 6 | 0.1 ms | 69 arguments |
| 1 min | 9 | 10 min | 51 | 0.9 ms | 564 arguments |
| 10 min | 6 | 70 min | 351 | 4.6 ms | 3,864 arguments |
| 70 min | 6 | 8 h | 2,451 | 33 ms | 26,964 arguments, not sent |
| 8 h | 4 | 41 h | 12,251 | 192 ms | 134,764 arguments |
| 41 h | 3 | 163 h | 49,001 | 784 ms | 539,014 arguments |

Three things are wrong, and the first turn's model has all of them: a paste
flattens the clipboard into the list, so the parts grow with the product of
the pastes and not with the work; every edit rebuilds the whole list and
sends it whole, to the server as one `/buffer_stitch` and to the window as
its `segments`; and once the stitch outgrows a packet the server never
receives it, so the editor waits for a `/done` that does not come and the
application hangs. The root of it is where the model was put: an
application's lists, their reading from disk and their peaks were placed in
the server, as if the server were the application, and every edit became a
message carrying them.

**The field's shape** (two reference applications studied with the user,
2026-10-23, described here by technique): the edit structure, the disk
reading and the peaks are the application's, in its own process, and the
real-time engine receives only samples already read. A track is an ordered
array of references to immutable blocks of samples of bounded size,
shared between the take, the clipboard and the history: a copy shares the
whole blocks and copies only the two partial ones at its edges, and a paste
splits one block at the insertion point and shares the rest, so the number
of entries follows the length and never the number of pastes. Or a track is a
playlist of regions, each a window onto a file with its fades, and an edit
changes regions. Either way a thread of the application reads the structure
ahead of the playhead into one ring per channel, following the transport's
position and its loop (a loop read straight through), and the real-time
callback only consumes the rings, mixes and runs the effects. An edit sends
the engine nothing: the structure changes and the reading thread refills. A
crossfade between overlapping regions is applied by that reading, on the
fly, from the regions' fade curves; a destructive one is a render of the
span into new blocks. The transport is owned by the engine side and
advanced by the real-time thread; the reader follows it, and a locate waits
for the reader to refill before it rolls (the pre-roll).

**The scope** *(the user, 2026-10-23)*. Only the design of the
applications that edit and mix audio changes: the audio editor and the
multitrack. The clients keep their live, offline and embedded servers, the
design of server and host to client stays, and so does the shared memory
between the clients, the host and the server. What changes is how these
applications are built from what exists, and that the server is cleaned of
what belongs to an application's domain.

**The model** *(decided with the user, 2026-10-23)*:

- **An application holds its engine.** An editing application is one
  program, natively and in a page: the host (its windows and drawing), the
  application's domain (`clausters-apps`, the document, the take's
  structure, undo, peaks, the disk reader, a multitrack's session file) and the engine
  (the node tree, the DSP, the transport, the effects), embedded and spoken
  to by direct calls: built commands through the engine's lock-free FIFO,
  garbage back through its FIFO, the transport read from atomics. No OSC
  between them, and no external channel. A client drives the application by
  its handler's verbs, as it does now, and never speaks to its engine.
- **The two domains are kept apart.** The engine knows no file, segment,
  list or peaks; the application knows no DSP beyond asking for nodes and
  effects.
- **A take is shared blocks, and an edit costs the edit.** The take's
  structure shares what a copy, a paste, an undo and a redo share, so a
  paste's cost and the take's size follow the length edited and never the
  number of pastes before it; the clipboard holds a reference. The exact
  structure (bounded blocks, or regions over files, or a tree of either) is
  the milestone's to measure against the pattern above.
- **The application reads its takes.** A thread of the application reads
  the structure ahead of the transport into one ring per channel, which a
  node of the engine consumes through memory both own, with no copy but the
  read into the ring. It follows the transport's position and loop, and the
  application pre-rolls it before a play. Fades, channel maps, seams and
  crossfades are applied in that read.
- **Everything is done with the core's functions, identical bit for bit**
  natively and in a page: the PCM reads and writes, a part's read with its
  fades and map, the peaks' summary, the offline render. A render the
  application needs (a gain, a mix, a stroke, a consolidation, peaks) runs on
  the core's offline render in the application's own threads.
- **Written once, for both applications.** The take's structure, the reader,
  the rings and the peaks are modules the audio editor and
  the multitrack share, with no code duplicated between them or between the
  native host and the page.
- **An effect is added to the application, not to the engine** *(the
  user)*. A client may send a def of an effect, in the application's
  context: where the application has a list of effects or plugins, sending
  it a def adds one to that list, and the application loads it into its
  engine and inserts it where it belongs.
- **The audio editor has no session file** *(the user, 2026-10-25,
  withdrawing the session file this turn first gave it, so the first turn's
  seventh decision holds again)*. A save consolidates the take into its
  file and the working folder goes when the editor closes, so an edit in
  progress is nothing a file would keep for later. What would need a file
  of the editor's own is one entry of Future directions ("Application crash
  recovery and persistent undo"): recovery after a crash, undo past a
  close, state that is not in the audio, and the peaks of a file kept
  across opens.
- **The server's transports keep their role** *(the user)*: patterns and
  sound generated in real time, sample-synchronous playback of files, and OSC
  and MIDI messages (messages, not buffers of samples). Optimizations of
  those stay; editing logic in general does not belong there.

**What `edit` gives a client** *(discussed with the user, 2026-10-23)*.
The verb's intention does not change: it opens the application and answers
the editor, which **stays the handler** the client drives the application
through, for both applications. What the client keeps is data it can use.

- **The audio editor** answers the editor; the edited **file** is the data
  the client uses. **Only sound files are edited** *(decided by the user,
  2026-10-23)*: `edit` of a `clausters.Buffer` goes, since a buffer is loaded
  in another server (the client's), which the application's engine does not
  reach.
- **The multitrack** opens from its session file: `edit` of a
  `clausters.document.SessionFile` (the file, not `clausters.Session`, the
  client's connection to a server: two things, kept apart by name) has the application resolve its
  sources, read its takes and play them on its engine. The `Multitrack`
  object stays a live handle: while the application has it open, a read or
  a write through it (`region.position = 2.0`) goes through the handler to
  the application, the document's one owner, so the client sees in the same
  object what a hand did and there are never two copies to keep in step;
  closed, it is a document the client edits and saves by code. The client
  writes a multitrack by code, reads it as data, and hands it to the
  application to hear it; it does not play or render one itself, and asks
  the application for that (an offline render with no window is one of its
  verbs).
- **What leaves the client**: `server=` and `sources=` on both editors, the
  playback over the client's server (`MultitrackEditor.playback`),
  `Session.load(server)` and the table of buffers it answers, and the
  client's loading plan (`editing_load`), in both clients.

**In a page** the same program runs with the engine in the audio worklet
and the application in a worker, sharing memory (a `SharedArrayBuffer`, wasm
with threads, and the origin isolation that needs). Moving spans with
`postMessage`, which copies, goes. **An editing application in a page
requires cross-origin isolation** *(decided by the user, 2026-10-23)*: it is
served with `Cross-Origin-Opener-Policy: same-origin` and
`Cross-Origin-Embedder-Policy: require-corp`, and the earlier rule that the
page's engine never uses shared memory, so as to embed in pages whose
headers nobody controls (`docs/decisions.md`, "The browser engine is one wasm
instance inside the AudioWorklet"), did not hold up and does not bind these
applications.

**What the server gives up** is `crates/clausters-server/PLAN.md`'s `S23`, widened to the
application's domain (the lists with file parts, their reading, the editor's
peaks and the cue serve an application and are audited there against the
transports' role above).

The milestones below replace what of `X28` and `X29` this turn changes;
what `X28` built that the model keeps (renders into a working folder, the
coordinator's per-completion waits, the changed-on-disk notice, the save
over the opened file) carries over.

- ✅ **X30 - An editing application holds its engine.** The host links the
  engine and speaks to it by direct calls, natively and in a page (the
  engine in the worklet, the application in a worker, over shared memory);
  the audio editor's playback, its transport and its nodes move from OSC
  steps to those calls; a client's verbs reach the application through its
  handler as before. **The design** *(the survey of 2026-10-23 and the
  user's answers the same day)*:
  - **Where the application runs today, and where it goes.** The audio
    editor's coordinator, operations and playback run inside the client's
    process (the Python client through its FFI, a page in its wasm): the
    client owns the window, takes its `/gui_event`s, walks the steps and
    sends their OSC to its server, and the host only draws. The standalone
    host already owns a multitrack and a take monitor and walks their steps
    itself (`host/instance.rs`). In this milestone the **host becomes the
    audio editor's owner**: it runs the coordinator of `clausters-apps` and
    its playback against an engine of its own, the same code natively, in a
    page and standalone.
  - **The client is the handler, through the host's doors.** `edit` of a
    `SoundFile` asks the host to open the application on it and answers the
    editor; the verbs go through `/gui_verb`, as now; what `call_json` and
    the editor's queries (`file`, `save`, `parts`) answer today comes back
    through a call door of the GUI protocol (an open and a call, with their
    replies, named when they are written). Both clients are the same thin
    handler, and the coordinator they run today through the FFI goes at the
    end of the milestone.
  - **The engine is spoken to with built commands, never OSC** *(decided by
    the user)*: the application builds the engine's `Cmd`s itself (a synth
    from its compiled def, a group, a transport command, a buffer) and
    pushes them through the engine's FIFO, with the engine's own device
    stream in the host's process. The building is shared with the server
    (the def compilation and the synth's construction its translator already
    does), taken as a library, not written twice.
  - **A page** keeps the engine in the worklet; the application runs in the
    host's wasm, over the shared memory the section above requires.
  - **Beside a client's server**: the application's device stream and a
    live server a client boots are two engines on one machine, as the user
    accepted.
  - **What the handler keeps** *(decided by the user, 2026-10-23)*. The
    audio editor's history is the host's: `shared_history=`, `context=` and
    `app=` leave the audio editor in both clients, and its undo order is
    shared only with the applications the host owns. `editor.transport` is
    the editor's own handle, with the verbs (`play`, `pause`, `stop`,
    `locate`, `loop`, `wait`) and the span a server's transport has, going
    through the handler to the application. `on_change` and `on_locate`
    leave the audio editor: a client asks the editor for its state when it
    needs it.
  - **The order of the work** *(2026-10-23)*. The reader the application
    reads its takes with, which `X32` names, came forward into this
    milestone, since typing the join's stitch for the engine would have been
    work `X32` throws away.
    - ✅ The audio editor's transport speaks typed ops.
    - ✅ The command translator has typed doors for nodes and defs.
    - ✅ The engine an application holds, and a playback's medium over it.
    - ✅ A stream reader plays frames its owner feeds; the application reads
      its take into those streams.
    - ✅ The coordinator plays on an engine its application holds; a play
      waits for its cue there too.
    - ✅ The application carries the coordinator's runs, renders and moves
      in its own process.
    - ✅ The GUI host owns the audio editor (`--audio`), its windows reading
      the application's engine.
    - ✅ The doors a client opens and calls the application through:
      `/gui_app_open` answers the window an application opened in, and
      `/gui_app_call` a member's verb, a query or an action, the action
      answered when it ends; both answered by `/gui_app_reply`, and the
      opener told `/gui_closed` (`docs/gui-protocol.md`). Both clients'
      `GuiHost` call them (`open_app`/`call_app`).
    - ✅ Both clients as the editor's handler, over those doors:
      `edit(SoundFile)` asks the host to open the application and answers
      `AudioEditor`, whose every member is a call (`member`, `query`,
      `do`), and `editor.transport` is an `AudioTransport` of the
      application's. `edit(Buffer)`, `server=`, `sources=`, `context=`,
      `shared_history=`, `workspace=`, `file=`, `buffer`, `save(buffer=)`
      and the client's coordinator went from both clients, and with them
      the shared undo order between two windows. Undo and redo are the
      window's event through `do`; the door gained the `actions` and
      `history` queries. A page's editor rejects until the next item.
    - ✅ The page: cross-origin isolation, shared memory, the engine in the
      worklet and the application in the host's wasm. **The design**
      *(opened 2026-10-24)*: one program in one wasm module over one
      shared memory, instantiated three ways: the host on the page's main
      thread, the application on a thread of its own with its threads
      (renders, a take's reader) in workers, and the engine's processing
      half in an AudioWorklet. Built commands cross
      the engine's lock-free FIFOs exactly as natively, since the FIFOs are
      in the one memory. A spike the same day compiled the host, the
      application and the engine to wasm with atomics and drew `gui.html`
      whole on that build in an isolated page, so WebGL takes the shared
      memory. The parts, in order:
      - ✅ **The applications' build of the host** *(the toolchain decided
        by the user, 2026-10-24)*: a second wasm build of the same host,
        with the applications compiled in and shared memory, made with a
        dated nightly pinned for that build alone (`-Z build-std` with
        `+atomics`, and the shared-memory link arguments); the ordinary
        build stays on stable and stays the one a component embeds with.
        A page loads the applications' build when it is cross-origin
        isolated (`crossOriginIsolated`), and the suite serves its
        application pages with COOP/COEP.
      - ✅ **Threads in a page**: the application's two spawns (a render,
        a take's reader) go through one door that is `std::thread`
        natively and a worker over the module and its memory in a page.
        The main thread never waits on a lock a worker holds, since a
        page's main thread cannot block: what it shares with a thread it
        reads with `try_` or through a channel it polls.
      - ✅ **A file layer**: the core's file calls (the PCM reader and
        writer, the peaks, the moves and removals, the probe, the server's
        reads) go through one door, `clausters_core::files`: `std::fs`
        natively, and in a page a synchronous call into the origin's
        storage made from a worker, which waits on the shared memory while
        the page's file worker does the work with its sync access handles.
      - ✅ **The application on a thread of its own**, natively too: its
        coordinator, editing context, engine and working folders are on a
        thread the host asks with messages and that answers with what the
        window draws (`host::audio_app`). A history step carried to its end
        with its renders, a header read, a folder made: none of it can wait
        on a page's main thread, and none of it waits on the window
        natively either. The door's open is answered once the file opened.
      - ✅ **The working folder in a page**: held by a Web Lock and swept
        when no tab holds it, as `src/base/workspace.ts` does now, from the
        application's thread through the file layer.
      - ✅ **The engine in the worklet**: `AppEngine::open` in a page makes
        the engine pair and hands the processing half to an
        `AudioWorkletNode` whose processor instantiates the module over
        the memory and processes it each quantum, beside the page's own
        engine for the client's server (`host/web/apps_engine.rs`,
        `apps-worklet.ts`), at the page's audio's rate.
      - ✅ **The audio editor in a page**: the host's audio window and the
        door built on wasm, `edit(file)` opening in a tab, the page
        examples served isolated (`tools/serve.py --isolated`) and an
        acceptance page in the suite (`audio-editor.html?isolated`: open,
        an edit rendered on a thread, a save, an undo, a pass played to
        its end), in Chrome and Firefox. What it took beyond the parts
        above: an offline render in a page serves its own file streams
        through the file layer (`server::render`), as the page's render
        worker does in script; an application's thread wakes the host's
        loop when it has said something, natively too (the loop read an
        answer only at its next input); and a thread spawns another
        through the page, since only the page makes workers.
  **Acceptance:** the audio editor plays, loops, stops and
  locates with no OSC between application and engine, natively and in a
  page; a client's verbs and the application's answers are unchanged in both
  clients; a live server a client boots beside it plays on undisturbed.
- ✅ **X31 - A take is shared blocks.** The take's structure, the clipboard
  and the history share what they hold; copy, paste, cut, undo and redo cost
  the span edited. **Acceptance:** the pattern above run to more than a
  hundred hours, each paste answering in a time that does not grow with the
  length or with the pastes before it, the window's update bounded by what it
  draws, and memory bounded by the structure's size, measured in release in
  `tests/`.
  *Done 2026-10-24* (`docs/decisions.md`, "A take is a tree of shared parts,
  held by reference"). The structure is a tree of the parts the list
  already has, regions over files, balanced and with shared immutable
  nodes (`clausters_document::parts::Tree`), not bounded blocks, which
  would render the edges of every copy. The clipboard names a copy the
  application keeps, a history entry names its takes by number and lets
  them go with the entry, the window is handed the tree by reference and
  composes a column from the nodes it holds whole, and the application's
  reader reads the tree from the frame asked. Measured over the pattern
  to 190 hours and 58,800 parts (`crates/clausters-gui/tests/shared_blocks.rs`):
  0.01 ms a paste from the first to the last, microseconds an undo or a
  redo, about 830 bytes told to the window, a whole picture in a few
  milliseconds, and memory grown under a megabyte. Left for `X32`, and
  done there: a take read at a rate other than its file's was counted again
  part by part when it was handed to the engine.
- ✅ **X32 - The application reads its takes, and draws them.** The
  application's reader thread fills the rings an engine node consumes,
  following the transport and its loop, pre-rolled before a play; the peaks
  are measured and read by the application through the core. **Acceptance:**
  a cued play sounds from its first frame, a loop across seams of three files
  plays with no silent frame, a locate never plays a stale frame, the audio
  thread neither allocates nor waits, natively and in a page.
  *Done 2026-10-25.* The reader, its rings, its loop and its cue came
  forward into `X30`; what this milestone found and did:
  - **The page played silence.** A page's engine read lists with the
    host-fed reader, which knows no fed stream, so the editor's transport
    ran over nothing; read through its meter, the page's editor played
    zero. Wherever the engine has threads (natively, and the applications'
    build in a page) `TransportDiskIn` is now the native reader, its thread
    a worker through `clausters_core::threads` (`docs/decisions.md`, "A
    page whose engine has threads reads its lists with the native reader").
  - **A take read at another rate** than its files' is counted node by
    node and kept by identity (`take::Counts`), so an edit is not counted
    again part by part; the engine counts the frames it installs.
  - **The peaks through the core**: a peaks file's head, where each array
    of each level is, and the walk over aligned blocks are
    `clausters_core::peaks` (`FileHead`, `aligned_blocks`), read by the
    pyramid in memory and the GUI host's block reader alike; the host
    kept its own copy of the format before. Measuring stays the
    application's offline render of `DiskIn` into `PeaksOut`.
  - **What the editor plays, asked**: the `output` query answers its
    meter's levels and the samples played as silence for want of a frame.
  - **Acceptance**, natively over a take of three files
    (`crates/clausters-app-engine/tests/reading.rs`): a cued play heard
    from its first frame under a rising ramp, a loop across both seams with
    no silent frame, and a locate that plays only where it was and then
    where it went; the fed stream's real-time half allocates nothing
    (`crates/clausters-server/tests/rt_safety.rs`) and takes no lock. In a page
    (`audio-editor.html?isolated`): a loop across the seams of three files
    reads the take on the editor's meter with no sample missing.
- **X33 - The audio editor's session file.** *Withdrawn 2026-10-25 by the
  user*: with a save that consolidates and a working folder that goes with
  the editor, a file that only keeps an edit in progress adds nothing. What
  a file of the editor's own would be for is in Future directions
  ("Application crash recovery and persistent undo").
- ✅ **X34 - The multitrack over the same modules.** *(Closed 2026-10-30
  with the user's by-ear and by-eye pass over `edit_multitrack` on the
  current tree.)* What `X29` asked
  (sessions of hour-long takes opening in the time of their peaks, a comping
  pass of quarter-second parts with no click or underrun), on the modules of
  `X30` to `X32`, regions with their fades and crossfades read by the
  application's reader. **First, the modules made shareable** *(a review of
  the audio editor's code with the user, 2026-10-25, before the multitrack
  is put on it)*. The audio editor's coordinator, its editing context and
  the editor itself still speak to each other in JSON inside one process,
  four strings deep for one gesture, a vocabulary chosen when two client
  languages ran the coordinator and kept after `X30` made its caller Rust;
  most of its awaits are answered at once by that same caller, and the path
  over a client's server the clients no longer take is still whole. The
  multitrack would copy all of it. The parts, in order:
  - ✅ **The path over a server goes**: the coordinator's endpoint medium,
    the join and its stitch, the `display` buffer, an editor opened over a
    buffer or saving into one, the awaits only a server needed, the
    recoveries that free server buffers, and the context's door with id
    spaces in both bindings, which no client calls (core ABI v95), with the
    audio branches the clients' history kept. A block in a server's buffer
    is refused by a paste, since the editor's engine does not reach that
    server. The coordinator's tests run over an engine that plays nothing,
    and the samples-level checks drive the application that holds the
    engine (`crates/clausters-app-engine/tests/coordinator.rs`).
  - ✅ **The coordinator is typed**: effects and awaits are Rust types, the
    context and the editor are called by their methods, and JSON is written
    only at a client's door and the C ABI; an await the application answers
    in place becomes a call, and only a render suspends a run. The takes a
    history or a clipboard names are held by the context, not by
    process-wide registries. *Done 2026-10-25:* the coordinator's driver answers
    every await through the application's `Services` and hands back only a
    render (`Editing::audio_act`, `audio_landed`, `audio_query`); a run
    answers a typed `Answer` and waits on a typed `Await`; the context's and
    the editor's doors have a form over values the coordinator calls, and
    the playback's JSON door went for typed calls. What stays JSON is the
    window's effects, which the host draws, and the editor's outcomes, which
    a client's door answers too. The lists, copies and takes are kept per
    context (`audio::shared::Shared`).
  - ✅ **The files split by what they do**: the context's door
    (`editing/door.rs`) and its tests, the coordinator
    (`editing/coordinator/`: its actions, its runs, a task carried out, an
    outcome carried out, and its tests), and the editor's gestures and
    edits, door and actions (`audio/editor/`), each a module of its own.
  - ✅ **The seam the multitrack plugs into**: the engine reads a take per
    reader rather than per audio file, and the driver of an application's
    runs and its thread in the host are written over an application, not
    over the audio editor. *Done 2026-10-25:* a `HeldTake` names its
    `reader` (an audio editor's file; a multitrack's track is another), the
    engine's readers are `app_engine::held::Readers`, and the application
    that holds the engine is `app_engine::app::App`, driving any member
    through the context's `Editing::start`, `land` and `query`, which hand
    an audio member's actions to its coordinator and answer a member with
    none that it runs none; what a member asks of its caller is
    `editing::Caller`. The host's application thread keeps its audio shape
    (its window's open reads a sound file's header, its bind names the
    audio window's widgets): the multitrack's window is what tells how the
    two differ, so the thread is widened with it, in this milestone.
  - ✅ **No vocabulary inside the process** *(2026-10-29)*. The first
    pass left the coordinator calling the context and the editor by their
    doors over values; now an action enters typed (`AudioAction`), the
    editor's `Outcome` has typed fields, the operations answer a typed
    `Protocol`/`Operated`, and what the application carries out of a run is
    a `Said` apart from the window's effects. A clipboard lease is carried by
    its number and let go.
  - ✅ **A track read by the application** *(2026-10-29)*. A region's
    reading is the core's (`clausters_core::regions`), a track's take the
    document's (`multitrack::read`, a track as wide as its widest region),
    and the engine's reader sums the regions of a track
    (`app_engine::take::PlacedRead`), heard against the old clip reader to
    1e-4.
  - ✅ **The multitrack sounds on the application's engine**
    *(2026-10-29)*. One feed reader per channel of a track (`mt.feed`), the
    playback over any medium, an edit of the regions making no node; the
    member driven by the application (`editing/multitrack_runs.rs`): open,
    events, verbs, transport, save, close.
  - ✅ **A session opens from its files** *(2026-10-29)*: headers read,
    peaks kept in the session's `peaks/` and measured by a render when
    missing, joins read as parts, a save writing paths inside the folder
    relative to it.
  - ✅ **The host holds the multitrack**, through the door
    (`/gui_app_open multitrack`): its window numbered by its roles, a box
    drawn from its take's file and peaks (the `lists` prop).
  - ✅ **Measured** (`crates/clausters-app-engine/tests/acceptance.rs`,
    release, by hand): four hour-long takes open in 1.3 ms against 18 ms to
    read their peaks, the process grows 22 MB, and a comp of 240 quarter
    seconds plays a minute with nothing starved, sample for sample.
  - ✅ **A box of notes plays in the application, and its roll opens
    there** *(2026-10-29)*. The event lanes' feeder is a struct of its own
    (`osc::server::lanes::EventLanes`) that the server and the engine an
    application holds both keep, fed on the application's turn; a
    session's sequences are bound to their boxes and saved as they are; a
    double click asks the host for a roll window, a notes member over the
    box's sequence in the same context, whose edits correct the
    multitrack's box and sound it again.
  - ✅ **`--session` opens the application** *(2026-10-29)*, on an engine
    on the machine's output, Save writing where `--save-to` says; the
    in-process server and the player are no longer started for it.
  - ✅ **The host's own multitrack path goes** *(2026-10-29)*: the
    `Owner`'s multitrack, its rolls, its tree drawn onto the multitrack
    widget, its sources loaded into an in-process server and its joins
    stitched there, with their tests; the `Owner` keeps the score editors
    `--score` opens. A roll in the application plays on a transport of its
    own (`editing/roll_runs.rs`): taken when its window opens, the space
    bar playing its sequence there on the engine, an edit or an undo heard
    while it plays (`NotesPlayback` over any medium, as the multitrack's
    playback is).
  - ✅ **Tracks wider than stereo** *(2026-10-29)*: a track plays at the
    width of its widest region, up to eight channels, through a strip of
    gains, a meter per channel and the folded matrix onto the master
    (`mt.route.N.M`; `crates/clausters-document/PLAN.md`, "A track is as wide
    as its widest region"); a four-channel take on a stereo multitrack is
    heard folded onto two (`clausters-app-engine`'s multitrack tests).
  - ✅ **A saved session opens in the application from both clients**
    *(2026-10-29)*: `edit(session)` over a session that has a file, and
    `SessionEditor` its handler, the same surface in both (the transport,
    the window's verbs, `output`, `save`), tested against a host that
    answers the door from a table.
  - ✅ **The rest of the clients' move** *(2026-10-29)*. The handler is
    `MultitrackEditor` in both clients, over a saved session or over a
    `Multitrack` as an untitled session (the door's `multitrack` option);
    the script's multitrack is the window's while it is open (the
    application's `handle`, a block recorded as one entry, the window's
    history) and holds what the window left it as when it closes
    (`/gui_closed id json`); a page keeps a copy brought to the window's
    after each of its own changes (`docs/decisions.md`, "A script's
    multitrack is the window's while it is open"). The server path went in
    both clients with its symbols (core ABI v96: the load, the stitch, the
    multitrack's playback and instance, the plan, and the context's doors
    that opened and bound a multitrack member), and `clausters_editing`'s
    `load` and `sources`. `edit_multitrack`, `load_multitrack`, `session`
    and `span_selected` are written over session files in both clients,
    and `multitrack-editor.html?isolated` opens a session from the page's
    storage, loops across the seams of three files with nothing starved,
    and takes a change of the page's into the window's history, in Chrome
    and in Firefox.

## The applications' engine is booted again with another configuration

*Opened 2026-12-17 by the user.* Continues "The second turn: an editing
application holds its engine" (`X30`), which gave the applications an
engine of their own in the host's process. That engine is opened once, on
the first application opened (`Host::audio_host`, a `MakeEngine` that is a
`FnOnce`), and lives until the process ends, with a configuration written
in code (`AppEngine::open_at`: the default output device, the device's
rate, `clausters_app_engine::workers()`, the default buses and the
applications' transports). A server a client boots is quit and booted
again with other options; the engine the host embeds cannot be, from a
client or from an application, so the same server behaves two ways
depending on who holds it. It is also what lets the applications' audio be
configured apart from a server a client boots for its own work.

- ⬜ **X81 - The applications' engine booted again with another
  configuration.** The applications' engine has a **configuration of its
  own** (output and input device, sample rate, period, channels, and the
  worker count, which `AppEngine::open_at` and `--workers` already take),
  kept with the host's settings and read when the engine is booted.
  Changing it **boots the engine again** while the host runs, from a verb
  the clients' handler calls and an application's menu is only a caller of
  (`docs/app-behavior.md`): the transports are stopped, the old engine is
  quit, the new one is booted with the new configuration, and **every open
  application is brought back onto it** as it was, its takes, its tracks'
  graph (`MultitrackPlayback::sync`), its transport's position, loop and
  end mark, and the clients' connection to the ring. Nothing a reader
  edited is lost across it: the takes are the applications' (`X31`), so a
  restart reads them again rather than holding them in the engine that
  goes. A configuration the device refuses leaves the previous one running
  and says why. The host is one, so the page boots its engine again the
  same way, on the page's output. **To decide first:** whether the device
  half and the computing half split, as an editor's on-demand session and
  its player already may (`docs/decisions/engine.md`, "One segment has one
  owner, and every other server on it is a guest"), so a change of device
  touches only the half that holds it; and which of the configuration's
  fields a running engine can take without a boot at all.

## Definition of done (per milestone)

The project rule: code plus tests, a clear commit message, this file's checkbox,
the developer and user documentation where the change touches them, and a
commented example when the feature is user-facing — the example being how new
visible behaviour is checked by eye. Both clients and the standalone host stay
green, the doors are declared in `docs/bindings.md`, and the client code an
application replaces is deleted in the same pass. A `docs/decisions.md` entry
only for a choice with non-obvious context.

## Future directions (to fold into milestones as they firm up)

Every entry carries a checkbox.

An entry that was done without becoming a milestone is ticked and moves whole
to [`docs/history/plans/apps.md`](../../docs/history/plans/apps.md) ("Future directions: the entries that were done"), so this list
holds what is open.

- ⬜ **Application crash recovery and persistent undo** *(ownership audit,
  2026-10-18; widened by the user, 2026-10-25, withdrawing the audio
  editor's session file, `X33`)*. Define recovery checkpoints, ownership of
  retained sample storage, cleanup after abnormal exit and format/version
  compatibility before treating spill files or the edit log as a recovery
  format. A successful file save and temporary history spill provide
  neither durable workspace recovery nor a promise of undo after restart.
  The audio editor's renders live in a working folder that goes when it
  closes, so recovering an edit or undoing past a close means keeping them,
  which that folder's rule does not. Decided with it, as the only reasons
  the audio editor would keep a file of its own:
  - **Recovery after a crash, and undo past a close**: the take's list, its
    history and the renders they name, kept until the editor reopens.
  - **State that is not in the audio**: an envelope not applied yet, the
    views and layers, the files open and in focus (kept since `X57`
    by the document's and the project's layers).
  - **The peaks of a file kept across opens**, so a long file opened again
    is not measured again: a cache of peaks, which needs no session, beside
    the file or in a tree of its own, and is what the multitrack's peaks
    ask too (`X29`, `X34`).

- ⬜ **What a bare window leaves to its handle** *(left by the entry above,
  2026-10-06)*. The reason a verb was refused is on the status line and not on
  the handle, so a client reading the answer cannot tell a refusal it could
  fix from one it could not. **The reason, done 2026-10-08**: the score
  editor's outcome carries it (`Outcome::refused`), and both clients keep it
  as the handle's `refused` -- set by a verb that answers false, cleared by
  one that goes through. Beside it, still waiting for a use rather than for a
  fix: a form's question (the path of a first Ctrl+S) has no window to be
  asked in, and the handle's `save` is the way; the chrome's other parts one
  at a time; and a switch while the window is open, which is the window
  composed again.

- ⬜ **The score editor's editing rules as modules of their own** *(the
  user, 2026-10-06: "the editing rules of the score editor should be
  modularized; they are very specific. It can be a later refactor, coherent
  with the other applications")*. What a press, a key and a verb mean is
  decided in four places today: the host's `score` element (what a press
  reports, by the page's `entry` and the modifiers), the editor's turn (which
  verb a window key is, by the mode), `score::verbs` (what a verb does to the
  items selected) and `score::selection` (what a selection is, and what a
  verb means over something that is no item). The last two are modules and
  pure; the first two are arms of a `match` inside a widget and inside the
  editor. The refactor names each rule once -- the context a gesture is read
  in, the meaning it has there -- in a module the editor consults, shaped as
  the other applications' are, so the notes editor's and the multitrack's
  rules can be read against it. Open: where the press's rule lives, since the
  host answers a press before any owner hears it (the core's `admits` table
  is the precedent: one table every renderer reads).

- ⬜ **What a score editor's hand expects and this one has not** *(listed
  2026-10-06, settling "A press on a score means what its context says" in
  `crates/clausters-gui/PLAN.md` against the field's conventions)*. Three, none of
  them a fix:
  - **The signs the engraver draws from the grid and the staff** -- a clef, a
    key signature, a time signature, a barline, a measure repeat -- are
    selected under ids the engraver mints, which name nothing in the model:
    no verb reaches them, and Delete over a change of clef does not take it
    back. They are written from the score definition and not as elements of
    their own, so naming them is a decision about how the changes are
    written.
  - **A sweep over blank paper selects what it covers.** A press on paper
    lets the selection go and a drag there does nothing; the field's editors
    select by a rectangle.
  - **A menu on what is pressed**, with the verbs that are that element's.
    The host has the menu bar and no menu at the pointer.

- ⬜ **Dynamics need a model of the instrument and of hearing** *(the user,
  2026-10-06, listening to the score editor's hairpins: what can be done now
  is a first reading, and the rest is a direction)*. A crescendo is now
  straight in **amplitude** from its first note's onset to its last one's
  (the entry "A hairpin's level" under "Found by use"), and that is a
  stand-in. What a performer means by it is straight in **loudness**, and
  loudness is not amplitude in decibels alone: it depends on the register,
  the spectrum, the duration and the instrument, so a perceptually even
  crescendo needs a perceptual model and the instrument's, not a curve
  through the level. What waits on those models:
  - **Inside the note or between notes is the instrument's.** A sustained
    sound (a bowed string, a wind, a voice) grows inside a held note; a
    struck or plucked one (a piano) only from one attack to the next. Today
    the reading says it once for the whole score (`dynamics_as`: `attack`,
    `curve`, `both`), and a held note's hairpin curve follows it; it belongs to each staff's
    instrument, which the model does not hold.
  - **Accents are thought apart from the level**, above all on an
    instrument whose amplitude is controlled continuously: an accent on a
    note inside a crescendo is an event of its own over the line, not a
    factor of the note's amp that its hairpin curve then scales from the attack on,
    which is what it is now.
  - **One fact in two places.** With `both`, a MIDI port hears the level in
    the attack's velocity and again in the expression controller, so an
    instrument that listens to both hears it twice; which part of the level
    each carries is a question of what the instrument does with each.
  - A dynamic written while a note is held (in another voice of its staff)
    does not move that note; whether it should is the instrument's too.
  - **The metric accent is a model of its own, built on these**: the
    interpretive one, which reads a meter, a phrase and a style, and is left
    as it is for now (a downbeat's attack times 1.2). Heard in the listening
    pass (the user, 2026-10-06): after a crescendo that ends on no dynamic,
    the next bar's accented downbeat falls back at once, so a following
    *subito p* sounds as if a decrescendo led into it; and inside a
    crescendo over quarters, the downbeat's hairpin curve starts from its accented
    attack and the next note attacks lower, a small dip in the line. Both are
    the accent as a factor of the note's amp rather than an event over the
    level.

- ⬜ **A glissando that arrives without a new attack** *(decided by the
  user, 2026-10-06, after the listening pass over glissandos: a glissando
  often means legato -- a trombone's -- and the page can say so without an
  instrumental or interpretive model)*. The notation is Xenakis': the note a
  glissando arrives at is written with its **notehead in parentheses**,
  which says it is not articulated again. MEI and verovio have it:
  `note@head.mod="paren"`, which verovio draws (and reads from MusicXML's
  `notehead parentheses`); the project takes that name and invents none.
  - **The rule of interpretation**: a note reached by a glissando whose head
    is in parentheses is not attacked. It joins the event of the note the
    glissando leaves, as a tied note does: one event for the two written
    lengths, its pitch curve moving over the first and holding at the
    arrival over the second -- one note-on, its pitch bend and one note-off
    in MIDI -- and both items name that event in the render's `items`.
  - **Glissandos chain**: notes written each with a glissando into the next,
    every arrival in parentheses, sound as one continuous line -- one event
    over the whole chain, its curve moving through every pitch in turn, as
    a tie chain is one sound however many notes it has.
  - **The palette** takes parentheses for an accidental as well as for a
    notehead: verovio encloses an accidental too (`accid@enclose="paren"`),
    the cautionary accidental's sign, so the entry is one family of two
    marks.
  - What it needs, all of it the model's growing as the ○ entries did: a
    field of the note's marks (`head_mod`) and one of its accidental's
    enclosure, their emission and reading, an `Op`, the palette entries, the
    interpreter's join, the render's items, the helpers in both clients and
    their tests.

- ⬜ **The files a document uses, gathered into a folder** *(left out of "The
  project: a work folder", 2026-12-04)*. A multitrack names sound files
  wherever they are, and its notes name defs of the user's store, so handing it
  to somebody means finding each. A verb that copies into a project what a
  document uses from outside it, and names the copies, is how the field does
  it. It is any document's and not the multitrack's alone. To settle: whether
  it changes the document or writes another, and what a def that exists in the
  project under the same name does.

- ⬜ **A window's settings saved with its file** *(left out of `X60`,
  2026-12-07)*. The multitrack window's grid, snap, ruler and editing
  policies (ripple, replace on overlap, automation follows, paste mode) are
  window state that a reopened file does not find, while its zoom and scroll
  are kept with it. The grid, the snap and the ruler are now the
  application's preferences too (`X82`), which a new window starts with. To
  settle: which of them are also the document's view (kept in its file, like
  the zoom, over the preference), whether the editing policies become
  preferences, and whether a script's verbs default to the window's.

- ⬜ **A script's own section of preferences** *(left out of `X82`,
  2026-12-20)*. The preferences' window shows what the applications declare
  and the code editor composes it over sections of its own; a script that
  opens windows of its own may want a section beside an application's, kept
  by the host with the rest. To settle: how a client declares it (the rows
  as data over the wire, read back as a value of its own), whose window
  shows it, and what becomes of a section whose script is gone.

- ⬜ **The chain of sections played live** *(left out of `X66`,
  2026-12-09)*. A chain is heard by flattening it into the timeline, one
  edit. Playing the timeline in the chain's order without writing it needs
  the transport to jump between sections, which the playback's lanes do not
  do.

- ⬜ **A plot of notes or of a symbolic score is a view, not an editor**
  *(the user, 2026-12-21)*. `plot` of an `EventSequence`, a `Timeline` or a
  `Score` opens the notes or the score editor through `edit`, read-only:
  the whole application (its engine, its document, its history, its
  verbs) with every edit refused at its door. That is `edit` with a flag,
  and a plot is meant to be light. A signal's plot already is: a `signal`
  element, `navigable`, in a bare window, drawn by the waveform's view
  (its peak pyramid, its rulers, the wheel's zoom and pan, the hover
  readout), with no application, document, history or engine behind it.
  Notes and pages take the same shape:
  - a `Score` is engraved (its `display_list`, the clients' binding of the
    one engraver) and the page goes to the host's `score` element in a
    scroll, as `score_view` builds it, with nothing behind it; notes asked
    for with `view="score"` are read into a `Score` first
    (`Score.from_events`, `Score.from_timeline`);
  - notes on a roll go to the host's `notes` element, not editable, in a
    bare window. The bare roll builder left both clients because its edits
    had nowhere to live; a plot edits nothing, so `plot` builds the element
    itself, as it builds a signal's, and the public builder stays gone.

  What it has to settle: what a plotted page and roll keep of navigation
  (the page's zoom and scroll, the roll's two axes) and whether they play,
  which a signal's plot does not; whether `plot` returns a `PlotWindow`
  for them too, with `set`; and what of the score editor's `editable` and
  the roll's read-only reason has a caller once `plot` no longer opens an
  editor (`edit(..., editable=False)` is public and may keep them). Both
  clients at once, with the plotting tour's notes step and the verbs
  chapter.

- ⬜ **Scrub and shuttle** *(found 2026-12-14)*. The sound heard at the
  speed and in the direction of a drag, to find a place by ear, and a speed
  held. **Waits on** the server plan's "A play that runs backwards", whose
  mapping it is with a direction that changes while it plays. To settle: the
  gesture (a tool, or a modifier on the ruler) and its verb.

- ⬜ **A file is edited in one format and written back by rules: the sequence is
  the pivot** *(decided with the user, 2026-12-23)*. Every editor of notes
  takes a file through three formats: the one it was in, the one it is edited
  in, and the one it is saved or handed back in. `EventSequence` is the general
  one, which holds what MIDI and MEI say, so the rules of conversion are
  between it and each of them.

  | Editor | Opened from | Edited as | Written as |
  |---|---|---|---|
  | Score | MEI | MEI | MEI |
  | Score, over a sequence | sequence | MEI | the sequence, after each edit |
  | Roll | MIDI | sequence | MIDI, MEI or sequence |
  | Roll | MEI | sequence | MEI, sequence or MIDI |
  | Roll | sequence | sequence | sequence, MIDI or MEI |
  | Roll, as MIDI | MIDI | MIDI | MIDI, MEI or sequence |
  | Roll, as MIDI | MEI | MIDI | MIDI, MEI or sequence |
  | Roll, as MIDI | sequence | MIDI | MIDI, MEI or sequence |

  The score editor's rows are what it does now. The roll's are what changes.
  Edited as a sequence, nothing is refused for what MIDI or MEI cannot say: the
  rules apply as the file is written. Edited as MIDI, as a sequencer does, the
  roll offers only what the specification says, which is what a sequence with a
  MIDI spec stated does today. So one roll is saved in any of the three, where
  today each format has its one file and another is a conversion into a copy.

  **What a file opens as, and what Save writes.** A MIDI file opens as MIDI and
  is saved as MIDI, in its own file. A MEI opens as a sequence and is saved as
  one: its first Save asks for a name, with the sequence's own file as the
  type, so a reader knows the format changed and the MEI is left as it was.
  The score editor does the same with a MusicXML file. MEI and MIDI are written
  from a sequence by choosing them.

  **Going from one way of editing to the other is a conversion a hand asks
  for**, never what opening, editing or saving does on the way: a MIDI file is
  converted to a sequence to add what only a sequence holds, and a MEI or a
  sequence is converted to MIDI to be edited as MIDI, which leaves behind what
  MIDI does not say (the notation, the defs and their keys, the joins between
  pitches). It is a copy in a roll of its own, untitled, as the *Convert to*
  entries make now.

  **The notation mode goes with what is edited, not with the file it came
  from**: every sequence has it, whatever it was opened or converted from, and
  no roll that edits MIDI does, so one is converted to a sequence first. The
  mode is the window's choice, and changing it changes nothing in the sequence.

  **Turning it on asks for what the page needs and the sequence does not say**,
  each thing by itself (the meter, the key, the shortest value, the writing of
  the voices), with the program's guess filled in, and asks nothing where all
  of it is said. The answer is kept in the sequence, so it is asked once. No
  origin is a case of its own: a file that states its meter is not asked for
  it, whichever kind it is.

  **The menus and the dialogs say it**, the mode as much as the opening and the
  saving. The window says which of the two it edits; the notation mode and its
  menu are disabled over MIDI, with the conversion they need as the reason; a
  verb that MIDI has no word for is refused naming the conversion that gives
  it; and the save dialog names each type with what it keeps, and what of this
  roll it would leave out before it is written.

  It takes the place of part of "A sequence states its format, and each format
  says which length it holds" (`docs/decisions/notation.md`): that a sequence
  is a page or a performance, and that the roll's mode follows. What that
  settled holds: no edit changes how a roll is edited, and each length is
  written where the format has it.

  **What the rules lack**, tried on 2026-12-23. Written as MEI, the curves, the
  markers and each note's def and its keys are left out and nothing says so; a
  write that loses something says what, first. A sequence holds no rests, so of
  a page read into one and written again two rests in a row come back as one,
  and a beam that ends on a rest is gone: the rests written are kept in its
  `notation` section. The time and key signatures of a MIDI file are not read
  (`read_smf`, `crates/clausters-midi/src/lib.rs:193`), so its page would be
  asked for a meter the file states: they are read into the sequence. The two
  entries of `crates/clausters-document/PLAN.md` on the conversion to notation
  (the markers, the velocities) come before.

  **Acceptance:** each row of the table, opened, edited and written, in both
  clients and the standalone host; a page opened in the roll and written as MEI
  with no edit is the page it was; and the manual's chapter says what each kind
  of file opens as and is saved as.

- ⬜ **A box of notes made from nothing** *(2026-12-24, exploring the history as
  a list)*. A hand has no way to begin a part in the multitrack: a box of notes
  comes only from File > Import > MIDI File..., and a script places a sequence of
  its own. To settle: the verb and where it is (a track's menu, a time range), and
  how long the box is. `X9.1`, the clone, makes one from another and not from
  nothing.

  *Found 2026-12-25, exploring the notes recorded:* a track of notes to record into has
  no verb either. A new track records the sound card until an instrument is put on it
  from the effects' panel, and neither a menu nor the manual's "Recording" says so.

- ⬜ **A gain that raises, among the audio editor's processes** *(2026-12-24,
  exploring the audio editor's processes)*. The gain curve goes from 0 to 1, by
  decision ("it attenuates and never boosts", `src/audio/editor/envelope.rs`), so a
  phrase recorded too quiet can only be met by lowering the others, and the Process
  menu has no gain and no normalize; the multitrack's Normalize is of a box. To
  settle: a gain and a normalize over the selection, or the curve's range up to the
  +6 dB of the mixer's levels. The manual says nothing of the range today.

- ⬜ **The punch and what is recorded, in sight** *(2026-12-24, exploring the
  recording)*. Once the selection it was made from is gone, nothing on the ruler
  says where the punch is, in a file opened again either: only its switch is lit,
  and "the punch is behind where the recording starts" cannot be understood. A
  hidden track that is armed records and only the list of the tracks says so. To
  settle: a span on the ruler, as the loop's, whether a hand moves its ends, and
  what the status line says as a recording begins and ends, which is "Record" for
  both.

## Found by use: the running list of fixes

These are not milestones and they are not future directions. They are what
**using the thing** turns up — an eye pass over an example, a path read while
doing something else, a behavior that is correct and unclear — recorded the day
it is found so it is not rediscovered, and kept here rather than inside whichever
milestone happened to be open at the time.

Every entry is a **checkbox**, so what is open reads as open at a glance and
nothing has to be inferred from where it sits. A fixed one is ticked, with the
record of what was wrong and why the fix is the shape it is, and moves whole to
[`docs/history/plans/apps.md`](../../docs/history/plans/apps.md) ("Found by use: the entries that were fixed"): this list holds what is
open, and that file is where a search for a fixed one ends.

Anything unresolved lives here or under "Future directions", both **after** the
tracks: never inside the milestone that happened to be open, and never among
finished work, where a pending item reads as done.

- ⬜ **An undo pressed in a plugin's own editor is the plugin's**
  *(2026-12-10, the user, checking the plugin editor)*. The editor is a
  native window the plugin draws, and while it has the keyboard Ctrl+Z
  goes to the plugin, which does nothing with it; the multitrack's undo
  works only from its own window. **The question:** whether the helper's
  window passes on the keys the plugin does not take (CLAP has no such
  call; a VST3 view answers `onKeyDown` with whether it used the key, and
  an X11 child that selects no key events lets them through to its
  parent) to the engine, and the engine to the window's owner as its key
  table would read them.
  *Found 2026-12-11, looking for the field's answer:* the X11 path reaches
  only a plugin whose child window selects no key events, and the common
  plugin toolkits select them, so the case this entry is about is the one
  that path does not cover. A key the helper's window does get has no way
  to the server but the audio plane's events, which edits travel by (a key
  kind there moves `PLUGIN_ABI_VERSION`), and what it does is checked only
  by hand, with a display and real plugins.

- ⬜ **A lane takes its notes whole** *(2026-12-20, closing the cost of an
  edit of one note)*. What plays a sequence is handed all of it on each edit
  (`/lane_set`): placed, written as JSON and read again. Of a note let go of
  in a roll of 5000, 15.7 ms, that is 8.6, and it is most of what still grows
  with the sequence; at 500 it is 0.9. **The question:** a command that amends
  a lane, its notes named by an id the lane does not have today, or the data
  handed typed where the engine is in the same process. Neither is felt until
  a sequence is thousands of notes long.
- ⬜ **The roll and the page disagree on how loud a note with only an
  amplitude is** *(2026-12-23, exploring the overview without a screen)*. A note with no velocity and the default amplitude, 0.1, is
  a velocity of 13 in the roll and an `mf` on the page beside it, which is
  written as soon as another note has a level of its own. Steps (scene
  `notes`): in the roll, `key 2` and a note drawn past the end. Both follow what
  is written ("A dynamic has a velocity and an amplitude, and one is not the
  other over 127", in `docs/decisions/notation.md`): the page reads the table
  and a performance's event stays at 127 times its amplitude. **The question:**
  whether the roll shows an amplitude by the table too, which makes the two
  windows agree and changes the velocity an amplitude is shown and sent as.
  Leaving it as it is gives a wrong result and not only two readings: one of
  those notes made louder by hand, from 13 to 40, goes from `mf` to `pp` on the
  page. A copy and a paste in the roll is enough (2026-12-24): what is copied states
  its velocity, 13, where the first notes state an amplitude, so the page writes `mf`
  and `ppp` over one velocity, and a conversion to notation makes it 88 and 16.

*What exploring the first two groups of widgets turned up (2026-12-24, a build
of `499d26ae8`, without a screen). Each was reported by one agent and
reproduced by another from a fresh session; the scenes are those of the
`app-exploration` skill, and the lines cited are that build's.*

- ⬜ **A page over a sequence writes its triplets as chords of eighths, and no
  hand can ask for them** *(2026-12-24, exploring the tuplets of a
  conversion)*. A wrong page. Steps (scene `notes`): in the roll, three notes
  at 2:2.0, .33 and .67 on the 1/8 T grid: the page beside it has an eighth and
  a chord of two, for notes that never sound together, while Convert to
  Notation... finds the triplets by itself. That tuplets are asked for is
  decided ("From the roll to the score"), and only a script's `tuplets` asks
  for them on a page. A design error: two readings of one sequence that
  disagree. **The question:** whether the page takes what the form would open
  with (`tuplets_of`, `src/notes/dialogs.rs`), or has the field in a panel of
  its own. The entry on beams and this one are the two things a page made from
  a roll still gets wrong.

- ⬜ **A note alone on its beat may be written as part of a tuplet by its end
  alone** *(2026-12-24, exploring the tuplets of a conversion)*. Steps (scene
  `notes_played`): convert with `Eighth` and `Triplets`: the lone notes at 1:2,
  1:4, 2:3 and 2:4 are written 1/12. It works as decided (`grids`,
  `transcription.rs:378`, weighs an end at a quarter of an onset). **The
  question:** whether a beat whose onsets the plain values place exactly may
  become a tuplet by its ends, which are played far less exactly than its
  onsets.

- ⬜ **A page converted from a roll sounds lengths it does not show: the
  question** *(2026-12-24, exploring the tuplets of a conversion)*. "What it
  sounds follows from what is written", says `crates/clausters-editor/docs/notes.md`,
  and a copy keeps the lengths that were played (0.75 of a beat for a quarter,
  scene `notes`) with nothing on the page that says so, while its file, opened
  again, sounds them whole ("A sounding length is not written onto the page",
  `docs/decisions/notation.md`). **The question:** whether the copy says that its
  lengths are not the page's, or the save does, or the conversion leaves them
  out.

- ⬜ **A box cut under another comes over it, and `layer` says what neither the
  picture nor the sound does** *(2026-12-24, exploring the fades)*. Misleads;
  what is heard does not change. Steps (scene `multitrack`): "loud" a beat over
  "comp", "comp" held, the cursor at 3:2.5, `key e`: the second piece of "comp"
  is drawn over "loud". A design error: the boxes of a lane are stacked by
  where they start and `layer` only breaks a tie (`ordered`, `area.rs:345`;
  `TakeLane::place`), while `Region::layer` says which one "draws and plays on
  top", and the manual says that with Layer "the one on top" is the one
  playing. Both play: a lane's regions are summed. **The question:** whether
  Layer hides what is under a box, which is a rule of what is heard, or sums
  it, and then the manual and the field's doc are what is wrong. In both the
  picture stacks by `layer`, and a cut keeps it. Missing test: the lower of two
  boxes that overlap is split, and the boxes over one instant keep their order.

- ⬜ **A return deleted leaves its bus and the sends to it: the question**
  *(2026-12-24, exploring a track's output)*. Misleads. The track of a return
  deleted leaves the sends to its bus, with nothing playing it, and no verb of
  the window or of a client takes a bus away. A group deleted takes its own
  with it unless something else uses it (`routing::sum_off`), which is no answer
  for a return, whose sends are its reason to be. **The question:** when a
  return is deleted, whether its bus and the sends to it go with it, or the bus
  stays and has a delete of its own.

- ⬜ **What the grid's Master cell takes away is said nowhere** *(2026-12-24,
  exploring a track's output)*. Steps (scene `multitrack`): "bass" with its
  output on a bus, its Master cell turned on in the routing grid: the bus's cell
  goes dark and the status line says "bass to Master on", and the bus's cell
  pressed again makes a send and not the output. It works as decided (a track
  has one output, and a bus's cell turned on adds a send). **The question:** the
  manual and the status line say that the output left the bus, or the bus stays
  as a send.

- ⬜ **A mono track fills every channel of a surround master, and its pan does
  nothing** *(2026-12-24, exploring the master's loudness)*. **A wrong
  result**, the LFE with it. Steps (scene `multitrack`): the master at 5.1 from
  the start, and played: "tone", panned right, is the same on the six meters.
  The song reads 7.6 LU more than in stereo (-5.6 and 2.0), which is what a mono
  signal copied at unity to those channels weighs, so the readings are right and
  the mix is not. A design error that nothing decided: past stereo a track goes
  out through `route_def`
  (`crates/clausters-core/src/graphs/mixer.rs:1360`), which duplicates a mono one
  on every output, and `track_graph` (`:1817`) puts the pan on the way out only
  where the master is stereo or less. A mono track's send to a wide bus does the
  same, and the master's own Pan moves nothing past stereo, from the source.
  The rule nearest to it (`crates/clausters-core/src/dsp/channel_matrix.rs`:
  a pan is the strip's) says the front pair, by the pan law, and nothing in the
  others, which is what a stereo track gets. **The question:** whether that is
  the rule, or a mono track has a place of its own in the field, which the strip
  has no control for. Missing test: in
  `crates/clausters-server/tests/offline/mixer_graph.rs`, a mono track into six
  channels at three pans is heard on the first two by the law, on no other, and
  its loudness is the stereo master's.

- ⬜ **The loudness range goes on after a stop** *(2026-12-24, exploring the
  master's loudness)*. **A wrong figure.** Steps (scene `multitrack`): `key m
  alt`, `key space`, `wait 9`, `key space`, `wait 7`: LRA goes from 1.5 to 5.9
  with nothing playing (from 1.6 to 16 once), and I moves by up to 0.2. A design
  error, since `ec907be62`: the meter is fed through the stop, on the premise
  that silence is under the gate ("The master's loudness is measured by its
  width, and a pass at a time", `docs/decisions/apps.md`), and for three seconds
  the short-term windows are part music and part silence, over the gate, and
  enter the range (`crates/clausters-core/src/analysis/loudness.rs:612`). The
  measuring has to stop where the transport's declick reaches zero. **The
  question, to settle with it:** a play after a pause starts both again, as the
  manual says, while everywhere else it goes on with the same pass
  (`MultitrackPlayback::resume`), so a song paused halfway cannot be read whole.
  Missing test: `the_masters_integrated_loudness_starts_again_with_each_play`
  allows I 0.3 and does not read LRA; both are the same four seconds after the
  stop.

- ⬜ **An instrument is inserted as an effect, and what says it is not heard
  has the wrong words** *(2026-12-24, exploring the master's loudness and a
  track's instrument)*. Steps (scene `multitrack_sounds`): the effects of "bass"
  or of the master, the browser at Instruments, a double click on "bell": the
  strip has it as an effect and nothing refuses it. It works as the manual says,
  which lists what is not heard under the chain, and that sentence, "no def of
  that name, or too wide for the bus", is neither. It happens on a track of notes
  too, under All kinds, since what decides between setting an instrument and
  inserting an effect is the kind filtered by and not the def chosen
  (`sets_instrument`, `src/effects.rs:314`). **The question:** whether the
  browser offers a chain only what it can hold, a refusal says why, or the
  sentence gains its case. Today the sentence cannot be read at all: see "A
  column that scrolls loses its bar to a label of several lines"
  (`crates/clausters-gui/PLAN.md`, Found by use).

- ⬜ **What an effect still had to sound is heard in the next play**
  *(2026-12-24, exploring a track's instrument)*. **A wrong result, heard.**
  Steps (scene `multitrack_sounds`): "keys" with "echo", played from 4:1 for a
  second, Stop, Home, play: its meter is high at the first measure, where the
  track is empty, however long the stop lasted. A design error: a stop is a pause
  and a locate (`Passes::stop`, `crates/clausters-editing/src/pass.rs:282`), and
  a pause keeps every node as it was, which is right for a pause and nothing
  decides for a stop. For the notes the same crate does
  (`notes_playback.rs:21`: one frozen would sound again on the next play). The
  server resets only voices (`crates/clausters-server/src/node/mod.rs:140`).
  **The question:** after a stop, whether the tail rings out, as a note's release
  does, or is cut and forgotten; and what is asked of a plugin. Missing test: in
  `crates/clausters-app-engine/tests/multitrack_playback.rs`, an echo played,
  stopped and played from an empty place is silent, and a paused one goes on.

- ⬜ **No curve over an instrument's control** *(2026-12-24, exploring a track's
  instrument)*. A curve drives any control of an effect, the instrument is an
  effect in the document, and no menu offers its controls (`fx_ports`,
  `src/multitrack/editor/effects_panel.rs:109`, walks the chain alone). **To
  settle:** what a curve does to a synth's def, made for each note (the value as
  the note starts, or a control mapped while it sounds), and to a plugin, which
  is one node; and what a note that says that control does over it. The entry on
  a curve's range comes before it.

- ⬜ **A cut inside a note ends it, and two texts say a cut is not heard**
  *(2026-12-24, exploring fades and tuplets together)*. Misleads. Steps (scene
  `multitrack`): "keys" held, Region > Split at the Grid: every note is let go of
  at the cut and the piece after it is empty, by the rule that a note that starts
  before a box's window is neither drawn nor played (`docs/gui-protocol.md`; the
  test `a_box_over_a_sequence_places_what_it_plays`). The manual and
  `docs/app-behavior.md` say that a cut away from a fade is not heard. **The
  question:** whether a piece that reads on from the one before carries its note
  through, so a cut of notes is not heard either, or both texts say that a note
  ends at the cut. Missing test, once it is settled: what plays before and after
  a cut inside a note.

- ⬜ **`Alt+R` closes the routing grid when it is behind the mixer**
  *(2026-12-24, exploring the mixer's strip whole)*. Steps: `Alt+M`, `Alt+R`, the
  Mixer's tab clicked, `Alt+R`: the grid's tab goes, and a second press shows it.
  The verb switches between shown and hidden (`Asked::of`, `src/panels.rs:124`),
  and a tab behind another counts as shown; nothing decides it. **The
  question:** whether the first press brings it to the front, and only one in
  front is hidden, for which the application has to know what the dock knows.

*What this exploration did not look at: the sound by ear (what is said to be
heard was read from the meters), the wheel, a plugin as an instrument or an
effect, templates, links and VCAs over a mix, the real window and a page.*

- ⬜ **A curve over an exponential control is drawn on a straight scale**
  *(2026-12-24, giving a curve its control's range)*. The panel's slider of a
  frequency turns exponentially, and the lane of a curve over it runs straight
  from 100 to 10000, so the octaves a hand works in are the lowest tenth of the
  lane. The `bpf` view has an exponential display scale and the multitrack's
  lanes have none. What is to be decided with it is how a straight segment
  sounds: the server's curve goes straight in the control's own unit, so on an
  exponential lane that segment is drawn bent, or is written with the
  exponential shape.
- ⬜ **A muted box and its crossfade: the question** *(2026-12-24, fixing the
  crossfades that outlived their overlap)*. A muted box crosses nobody
  (`TakeLane::crossfaded`), so the box it crossed goes on fading into silence
  after a mute, until the next edit of the track takes the crossfade away, and
  then an unmute does not bring it back. **The question:** either a mute writes
  no fades and no later edit does for it (the crossfade stays while the boxes
  overlap, muted or not, and an unmute sounds as before), or a mute takes the
  crossfade away at once and an unmute makes it again. The first loses nothing
  and leaves the fade heard; the second is heard right and rewrites the fades'
  shapes unless they are kept somewhere.
- ⬜ **What a snapshot keeps of a send: the question** *(2026-12-24, fixing what
  it kept of an instrument)*. A send's level, pan and mute are kept, and the
  manual now says those three; its tap, a track's output and a meter's point are
  not. **The question:** whether they are values of the mix, which a recall
  would put back, or the routing, which it leaves as it is now.

*What exploring the next two groups of widgets turned up, the panels and lists
and the effects and processes (2026-12-24, a build of `3b25ca2ca`, without a
screen). Reported and reproduced as the ones above; the lines cited are that
build's. The gravest first.*

- ⬜ **A roll keeps the history of the tune it let go of, and an undo writes it
  into the next file** *(2026-12-24, exploring the history as a list)*. **Loses
  work.** Steps (scene `notes`): File > Convert to MIDI 1.0, in its window a note
  moved, `key n ctrl`, Don't save, `key z ctrl`: the note of the old tune is in
  the new roll. With another file opened instead, its History lists the old
  tune's edits, and an undo and a save wrote a note of the old tune into that
  file. Close File is the same. A programming error: `object_id`
  (`src/editing.rs:486`) names the object of the audio, multitrack and score
  editors and answers 0 for the notes, whose `binding` starts at 1
  (`src/notes/editor.rs:508`), so `file::close_order` closes an order that was
  never made. It breaks "nothing walks back across the change"
  (`docs/app-behavior.md`). Missing test: a roll edited, then a new, an open and
  a close: nothing to undo, and the list holds only Start; the multitrack has
  this test. **Beside it, a design error** that fixing that leaves, met only
  where a script opens a roll and a page over one sequence: New, Open... and
  Close File in the roll empty the sequence both hold, and the page goes on
  drawing the tune. **The question there:** whether the roll takes a sequence of
  its own and leaves the page's alone, or the page goes with it.

- ⬜ **A sound file that changed is drawn, and measured, as it was**
  *(2026-12-24, exploring the effects between two applications)*. **A wrong
  result, written in the document.** Steps (scene `multitrack_studio`): a source
  opened in the audio editor from Sources, a gain curve applied, saved, closed:
  the multitrack, the multitrack opened again and a new audio window all draw
  the old samples, and all play the new ones. With a file rewritten at a tenth
  of its level, Normalize wrote a level of 2.0 where 20 was right; a file made
  louder would clip. The statistics in Sources stay the old ones too, and Strip
  Silence and Split at the Transients read the same peaks, from the source. A
  file another program writes meets it as well. Causes, each enough by itself:
  - the editors ask only whether a peaks file exists
    (`src/multitrack/sources.rs:195` and `take`, `src/audio/editor/sources.rs:69`),
    and `envelope` (`src/multitrack/editor/region_verbs.rs:606`) and the
    statistics (`src/multitrack/editor/sources_panel.rs:183`) check no age;
  - the host's reader allows two seconds (`PEAKS_AGE_SLACK`,
    `crates/clausters-gui/src/host/disk/answer.rs:86`), reads a file's date once,
    and keeps the first peaks named for a file;
  - it keeps files open by their path
    (`crates/clausters-gui/src/host/disk/native.rs`), and a save puts another file
    there, so what it reads is the one deleted.

  The last is a programming error and the others a design error: nothing says
  which version of a file a summary is of, and nothing tells its readers that a
  path was written. Missing tests: `take` over a file newer than its peaks, or
  of another length, answers a measure; a file replaced between two asks is
  answered by the new one's summary (`host/disk/tests.rs`); a Normalize after the
  take is rewritten gives the new peak's gain.

  *Found 2026-12-24, exploring tempo and recording together:* where the source had
  been played before the edit, the open multitrack plays the old samples too, and a
  Freeze or a render gives the new ones, so what is heard and what is rendered are
  not the same. The thread that reads the tracks keeps its files open
  (`Files::read`, `crates/clausters-app-engine/src/take.rs:922`) and the layout of
  each path for the life of the engine (`Headers`, line 896), so a file saved longer
  may be cut at its old end. It is one more reader nobody tells. **The question:**
  whether a box follows a source edited in the program's own audio editor, or keeps
  the samples it had, as a take pasted elsewhere does. Missing test
  (`tests/multitrack_playback.rs` there): a region played, its file replaced by a
  shorter one, played again: the new frames, and those a freeze gives.

- ⬜ **A track's comment is lost as soon as its field is left** *(2026-12-24,
  exploring the list of the tracks)*. **Loses work**, every time: no comment
  typed by a hand is kept. Steps (scene `multitrack_long`): the inspector shown,
  a track held, a text typed in Comment, another track held and the first again:
  the field is empty, with no star and no entry of the history; `Ctrl+S` with the
  caret in it empties it, and a close asks nothing. A programming error: a text
  field reports what it holds as the event's tag, with no values
  (`docs/gui-protocol.md`), and `comment_event`
  (`src/multitrack/editor/comment.rs:81`) reads `values.first()`. Its test
  (`a_track_s_comment_is_typed_in_the_inspector_and_written_by_a_script`) sends a
  `value` tag no field sends. The same report takes a comment that says exactly
  `focus` for the field's focus. Missing test: the text sent as a field sends it,
  and one in the host that types into the field and reads the track's comment.

- ⬜ **The effects' browser turns a name typed into "null" and stays empty**
  *(2026-12-24, exploring the mix)*. **Blocks a task**: nothing can be inserted
  from that window any more. Steps (scene `multitrack_studio`): `key e alt`,
  `click 848 389`, `key c`: the field says `null` and the list is empty, and no
  letter, delete, kind, tag or reopening of the panel brings it back. The audio
  editor's list of processes is the same. A programming error, and the one of the
  comment: `SEARCH` (`src/effects.rs:1017`) reads `values.first()`, else `Null`,
  whose text is "null", so the reading of the tag under it never runs. Missing
  test: `said("fx:search", "comp", &[], ...)` leaves "comp" and lists the
  compressor, and an empty tag brings every row back. Worth one reading of a
  field's text for every panel, since each has its own today.

- ⬜ **A box's roll outlives its box, and an edit in it drops the redo that
  brings the box back** *(2026-12-24, exploring the history as a list)*. **Loses
  work.** Steps (scene `multitrack`): a MIDI file imported, its box opened, in the
  roll `key z ctrl` (the box goes, the roll stays), a note moved,
  `key z ctrl+shift`: there is nothing to redo. With the box deleted instead, an
  edit in the roll enters the multitrack's history and shows nowhere. A design
  error: nothing relates a roll to its box being there; the one rule closes the
  rolls when the whole multitrack goes. **The question:** whether the roll closes
  with its box, or stays and refuses edits, with the reason, until a box reads the
  sequence again. Missing test: import, open the roll, undo, edit in the roll: the
  edit is refused or the roll closed, and the redo is still there.

  *Found 2026-12-25, exploring the notes recorded on a track:* a recording undone with
  its roll open is one more way in, and there an edit in the roll loses the
  performance, but for its file in `sequences/`.

- ⬜ **A preset's name stays for another effect, and one press writes over the
  preset** *(2026-12-24, exploring the mix)*. **Loses work**: a preset is a file
  and no undo brings it back. Steps (scene `multitrack_studio`): a compressor's
  settings saved by a name, another track's chain chosen, a compressor inserted
  there: the name is still in the field and "Replace preset" lit, with nothing
  typed. A design error: `preset_name` is the panel's, and neither `chain_chosen`
  (`src/multitrack/editor/effects_panel.rs`) nor a choice in the chain clears it.
  Missing test: after another effect or chain is chosen the name is empty and the
  button disabled.

- ⬜ **An effect removed leaves its curve, which the next one may take**
  *(2026-12-24, exploring the mix)*. **A wrong result.** Steps (scene
  `multitrack_studio`): a compressor on a track, a curve over its amount, the
  compressor removed: the lane stays, active, drives nothing and is saved. With
  the chain emptied, the next effect inserted takes the same id, and the old curve
  drives it. A design error: `set_effects`
  (`crates/clausters-document/src/multitrack/edit.rs:1482`) looks at no curve, and
  `mint` (`crates/clausters-document/src/multitrack/effects.rs:158`) gives a freed
  id again. **The question:** whether the curve goes with its effect, in the same
  entry, or stays and says that it drives nothing. An id given twice is a fault
  either way. Missing tests, in the document: no curve is left owned by an effect
  that is not there, or it is marked, with the undo bringing both back; an insert
  after a removal takes no id a curve names.

- ⬜ **The history's "saved" never leaves Start** *(2026-12-24, by most of the
  explorers)*. Misleads, in the four applications: after a save the title loses
  its star and the list goes on saying that the state saved is the first; after a
  Save As a row that says "saved" has the star. `history_state` tells a script the
  same. Steps (scene `audio`): a Reverse, `key s ctrl`, View > History. A
  programming error: no application calls `History::mark_saved`
  (`crates/clausters-document/src/history.rs:959`), and a history is made saved at
  0; the test of `src/history_list.rs` calls it by itself. To settle in the fix:
  an order over several documents has one mark and cannot say which was saved.
  Missing test: in each application, an edit and a save, and the row that says it.

- ⬜ **A new roll's own file is said to hold more than the roll writes**
  *(2026-12-24, exploring the history as a list)*. Misleads, on every save. Steps:
  in a roll of its own `key n ctrl`, a note, Save As, another note, `key s ctrl`:
  the alert says that the save loses the file's tracks and all that is not a note.
  A programming error: `notes::blank` (`src/notes.rs:54`) has no tempo, so its file
  states none; `EventSequence::from_midi` reads that as 120, and `merged_smf`
  (`src/notes/file.rs:260`) compares the two and gives up the merge. Missing test
  (`src/notes/file/over_tests.rs`): a blank sequence written and written over loses
  nothing.

  *Found 2026-12-24, exploring tempo and recording together:* a wrong result with
  the same root, which `blank` alone would not mend. A roll that plays at the 60 it
  has by default (the box "keys" of the scene `multitrack`, converted to MIDI 1.0
  and saved) opens again at 120, twice as fast. The owner of both is
  `to_midi_over` (`crates/clausters-document/src/events.rs:609`), which writes no
  tempo where the sequence states none, and `from_midi` (line 641), which reads
  none as 120; the writer of MIDI 2.0 does the same (line 716). Missing test: a
  sequence with no tempo, written and read back, lasts the same seconds, in both.

- ⬜ **With the effects' panel open, the menu of a box or a track does not open,
  and a track let go stays held** *(2026-12-24, exploring the mix)*. Misleads.
  Steps (scene `multitrack_studio`): `key e alt`, `click 320 440`,
  `context 130 240`: no menu, and the second press opens it. `context 130 240`,
  `key Escape`, `click 320 440`: the track's header and the box are both drawn
  held, and Delete takes the box. With the panel closed both are right. One design
  error: the box held is a row of the panel's list of chains (`chain_owners`,
  `src/multitrack/editor/effects_panel.rs:224`), so holding another publishes the
  window again, which closes the menu just opened
  (`crates/clausters-gui/src/host/define.rs:170`), and does it between the two
  halves of one report (`marked`, then `tracks_marked`), so the tracks are stated
  as they were before the press. It breaks "What the hand holds outlives a window
  composed again" (`docs/app-behavior.md`). Missing tests: the panel shown, tracks
  held and then a box: no window is published, or one that holds no track; and a
  menu opened by the press that changes the box held stays open.

- ⬜ **What an effect takes away stays on its meter after a stop** *(2026-12-24,
  exploring the mix and the audio editor's processes)*. Misleads: it reads -20.3 dB
  over silence, on a track of the multitrack and in the audio editor. Steps (scene
  `multitrack_studio`): a compressor on "tone", play over "comp", stop. A
  programming error in two places: `MultitrackPlayback::zeroed`
  (`crates/clausters-editing/src/playback.rs:624`) fills the meters' buses and not
  the reductions', and the audio editor's playback
  (`crates/clausters-editing/src/audio_playback.rs:514`) fills none. Missing test,
  in both: a stop and a pause fill the bus an effect says its reduction on.

- ⬜ **An undone move in a chain leaves the other effect chosen** *(2026-12-24,
  exploring the mix)*. Misleads: the next Remove or slider acts on the wrong
  effect. Steps: two effects on a track, the first chosen, Down, `key z ctrl`. A
  design error: `Effects::selected` (`src/effects.rs`) is a place in the chain,
  where the document names an effect by its id. Missing test, beside
  `an_undone_insert_takes_its_row_from_the_effects_panel`: the effect chosen after
  the undo has the id it had.

- ⬜ **A sidechain leaves its bus and its send behind** *(2026-12-24, exploring
  the mix)*. Misleads. Steps (scene `multitrack_studio`): a compressor's Sidechain
  put on a track, on another, on Its own input: both "Sidechain ..." buses stay,
  each with its send, in the grid and in the file. With the track it listens to
  deleted, the compressor goes on naming a bus nothing feeds, and nothing says so.
  A design error: `sidechain_fed` (`src/multitrack/editor/effects_panel.rs`) makes
  them and takes none away, as `routing::sum_off` does for a group. To settle with
  "A return deleted leaves its bus and the sends to it: the question". Missing
  test: a sidechain set, changed and taken off leaves the buses and sends it began
  with.

- ⬜ **An undo or a redo of a process drops the selection** *(2026-12-24,
  exploring the audio editor's processes)*. An extra step each time, in the round
  a process is tried by: apply, undo, adjust, apply. Steps (scene `audio`): a
  range, Reverse, `key z ctrl`: the length goes to 0. A design error: an entry
  keeps the cursor and no selection (`placed`, `src/audio/editor/gestures.rs:31`),
  and the step clears it. The rule (`docs/app-behavior.md`, "An undo puts the
  cursor back") is written of a paste, which moves the frames; a process moves
  none, and an applied gain curve keeps the selection. Missing test: select,
  reverse, undo, redo, and the selection is the same; a cut still leaves none.

- ⬜ **A track frozen says nothing in the effects' panel until it is drawn again**
  *(2026-12-24, exploring the effects between two applications)*. Misleads; the
  manual says its chain says *Frozen*. Steps (scene `multitrack_studio`): the
  panel on "tone" with an echo, Freeze from its menu. A programming error: the
  notice is added when the panel is composed, and a render that lands
  (`src/editing/multitrack_renders.rs`, about 195) composes nothing. Missing test:
  `a_frozen_track_unfreezes_at_once` composes the window itself, and should ask it
  of what the landing answers.

- ⬜ **"Used" in Sources is not counted again after an undo** *(2026-12-24, found
  by a verifier)*. A wrong figure. Steps (scene `multitrack_new`): two files
  imported, Sources shown, `key z ctrl`: no box is left and the row says 1. A
  programming error: `sources_said` is called after an import, a placement, a
  measure and a render, and after no other edit; a box deleted or duplicated
  should be the same, from the source. Missing test: the effects of the undo set
  the list with 0.

- ⬜ **A page over a sequence offers a Save that is always refused** *(2026-12-24,
  exploring the history as a list)*. Misleads: Save As refuses after a name was
  chosen. Steps (scene `notes`): `window 1049809`, `key s ctrl+shift`, a path,
  `key Return`. A programming error: the menu leaves out New, Open... and Close
  File for such a page and keeps the saves (`src/score/menu.rs`, about 520), and
  the editor asks `no_file` for the first ones only (`src/score/editor.rs:475`).
  Missing test: the menu has neither save, and `save_as` opens no form. With it, a
  sentence of the manual (`notes.md`): a roll "opened beside another window over
  the same sequence" has no file verbs is said of the window opened second.

- ⬜ **The history's entries do not say what was done** *(2026-12-24, by most of
  the explorers)*. Misleads where a state is looked for by its row. The rule is
  that an entry is named by what was done and never by the structure it wrote
  (`docs/app-behavior.md`), and these are not:
  - the audio editor's "Set gain envelope", for a point added, moved, taken off
    and for a Reset, and "Process", whatever its effects
    (`src/audio/editor/envelope.rs:319`, `process.rs:114`);
  - "Articulation stacc" and "Dynamic" on the page, the same words when one is
    taken off (`src/score/verbs.rs:262`), where the menu says Staccato and names
    the dynamic; "Transpose" for the roll's Step Up;
  - "Import audio files", which names no file (`src/multitrack/import.rs:279`), and
    "Set an effect", which names neither effect nor control (`parameter_label`,
    `crates/clausters-editing/src/multitrack.rs:1664`);
  - "Move tracks" from the list and "Move the tracks" from a header, one action
    (`src/multitrack/editor/tracks_panel.rs:318`);
  - the column *In*, which says "events" for the notes of every box
    (`window_history`, `src/editing.rs:960`), so two boxes cannot be told apart;
  - "Trim a clip" for a split, named by the first edit it makes, and "Draw a curve"
    for a fade (`named`, `crates/clausters-editing/src/multitrack.rs:1732` and 1706).

  Programming errors but for one word, **a question:** the history says "clip",
  the rule's own example, and the manual says "box" everywhere. Missing tests: the
  labels of each application's menu against its entries, on and off apart; two
  boxes' rolls edited have two names in *In*.

- ⬜ **The panel of a process: a button lit that refuses, and values cut**
  *(2026-12-24, exploring the audio editor's processes and the mix)*. Cosmetic.
  Apply is drawn as available with an empty list or a flat curve, which the menu
  greys (`src/audio/editor/in_hand.rs:186` gives its buttons no `enabled`). An
  effect's values lose their end and with it the unit ("-6.71...", "Cur..."), at
  any width of the panel: `text_width` (`src/effects.rs:140`) measures the text at
  four points of the range, whole numbers in a range of -18 to 18 dB. The chain's
  list cuts its second row. Missing tests: Apply is enabled where the menu's entry
  is; `a_value_has_room_for_the_longest_of_its_range` over a range in decibels,
  and "Curve".

- ⬜ **A file imported twice is two sources: the question** *(2026-12-24,
  exploring the files heard before they are opened)*. Steps (scene
  `multitrack_new`): one file imported twice: two rows of the same name, each Used
  1, and two sources over one path in the file saved. `fresh`
  (`src/multitrack/import.rs:189`) looks for none. The sources of an import undone
  stay for the redo, as decided, and a save writes them too, which nothing states.
  **The question:** whether an import finds the source its path already has, and
  whether a save leaves out what no box and no redo of a reopened file can use.

- ⬜ **A group's comment cannot be written by holding its header: the question**
  *(2026-12-24, exploring the list of the tracks)*. Two rules that meet: a press on
  a group's header holds it with every track it holds, and the inspector's comment
  takes one track. The group's row in the list holds it alone, and there the field
  works. **The question:** whether a group held with only its own is read as that
  group (`commented`, `src/multitrack/editor/comment.rs:28`).

- ⬜ **What of a process in hand is in the history: the question** *(2026-12-24,
  exploring the audio editor's processes)*. The points of the gain curve are
  entries and the list of effects is in none, as decided ("The list is window
  state", `docs/history/plans/apps.md`), while the manual says that both are worked
  the same way. So `Ctrl+Z` after an effect is inserted takes back the last edit of
  the sound, in silence, and a Reset of the list cannot be undone. And an applied
  curve undone comes back hidden (`docs/app-behavior.md`), so the undos after it
  take off points nobody sees; that was decided before a process was in hand.
  **The question:** whether the list's changes are entries as the curve's are, and
  whether the undo of an Apply puts the process in hand again. If neither, the
  manual says both things.

  *Found 2026-12-25:* an undo after a Cancel of the curve does the same as after an
  Apply, and two explorers read "One undo brings the curve back" as seeing it.

- ⬜ **Freeze over several tracks held freezes one: the question** *(2026-12-24,
  exploring the effects between two applications)*. Its entry in a track's menu
  names the track under the pointer (`crates/clausters-gui/src/host/elements/multitrack/context.rs:394`),
  while Delete in the same menu takes every track held. `docs/app-behavior.md` has
  a rule for each. **The question:** which entries of that menu act on all that is
  held.

- ⬜ **Import says nothing of how a file is brought in while the multitrack has no
  file** *(2026-12-24, exploring the files heard before they are opened)*. As
  decided, an untitled multitrack skips the form and reads the files where they
  are; the manual ("Bringing files in", `multitrack.md`) says that it always asks.
  With it, *In the sources only* needs no folder and cannot be chosen there
  (`import_answered`, `src/multitrack/editor/files.rs:250`). The manual is to say
  it, or the form to open with what it can offer.

*What exploring the tempo, the metronome and the recording turned up (2026-12-24, a
build of `ec6a7e5f9`, without a screen). Reported by one agent and reproduced by
another from a fresh session; the scenes are those of the `app-exploration` skill,
and the lines cited are that build's. Notes recorded on a track and into a roll
landed after it, and the causes were read again there.*

- ⬜ **A take under way is lost by a close, and an undo takes the edit before it**
  *(2026-12-24, by two explorers of the recording)*. Loses work. While a take is
  recorded, and for the half second it takes to land after a stop, the window does
  not read as unsaved: Close File, the window's Close and New ask nothing, and the
  take is on no track when the file is opened again, its sound left in `audio/`.
  With another edit unsaved the question comes, and its Save writes the file without
  the take. An undo pressed in that half second takes back the edit made before the
  recording, the take lands on top, and the redo is gone. Steps (scene
  `multitrack_new`): a track added and armed, saved to a path, `key r ctrl`, `wait
  2`, File > Close File, Open Recent. A design error: a take under way lives only in
  `Tracks::recording` (`src/editing/multitrack_runs.rs:44`), which
  `unsaved_contents` (`src/multitrack/editor/document.rs:292`), the save, the close
  (`stop_multitrack`, `multitrack_runs.rs:1681`) and the undo do not ask about. The
  head of `src/editing/multitrack_recording.rs` states the close as meant, against
  the rule of `docs/app-behavior.md` that a close of unsaved work asks; by it, what
  a track of notes had taken is kept nowhere. Missing tests
  (`crates/clausters-app-engine/tests/recording.rs`): with a take rolling or
  arriving the window is unsaved, a close asks, and a Save from that question writes
  the take; an undo between the stop and the landing takes the recording back or is
  refused, and never touches the edit before.

- ⬜ **A recording dropped with its file leaves its red span, in another multitrack
  too** *(2026-12-24, exploring the first recording of a new multitrack)*. Misleads:
  after the steps of the entry before, a press on the lane or a play draws a span
  being recorded with nothing armed, until another recording begins. After File >
  New it is drawn on the new multitrack's first track, since the ids start again. A
  programming error: `stop_multitrack` (`src/editing/multitrack_runs.rs:1682`) drops
  the recording and does not draw it gone, and `let_go_presentation`
  (`src/multitrack/editor/document.rs:427`) clears what is armed and not the
  recording. Missing test: after New, Open or Close over a recording, the
  `recording` prop is empty.

- ⬜ **A recording with a pre-roll, or begun from a pause, lands too long and late**
  *(2026-12-24, by two explorers of the recording)*. A wrong result: the box is
  longer than what was recorded by the run-up, exactly (5.227 s where 1.227 were
  recorded, with a bar of 4 s before), its end is blank and covers what the track
  held there, and it lands some five seconds after the stop, with Record refused
  meanwhile. Stopped inside the pre-roll, a blank box lands. The sound itself is in
  its place. Steps (scene `multitrack`): a new track armed, Pre-roll on, the cursor
  at 2:1, `key r ctrl`, `wait 5`, `key space`, `wait 10`; or, with no pre-roll, a
  play paused past the cursor and `key r ctrl`. It is a race, lost nearly always. A
  programming error: the recording is taken as begun when its transport rolls and is
  past its start (`Stretch::seen`, `src/editing/stretch.rs`, which a roll's
  recording uses too), and `AppEngine::rolling`
  (`crates/clausters-app-engine/src/lib.rs`) says so of a play still waiting on its
  cue, whose position is the one it had before. With a punch the length is right.
  Missing test: `a_count_and_a_pre_roll_come_before` (`tests/recording.rs` there)
  checks where the region starts and not its length; the length, that it lands
  within a second, that a stop inside the pre-roll lands nothing, and a recording
  begun from a pause.

- ⬜ **Boxes a tempo moves are not settled: no crossfade, and their curves stay**
  *(2026-12-24, exploring the tempo of a multitrack)*. A wrong result, heard: two
  boxes fixed on the beats that a faster tempo makes overlap get no crossfade until
  another box is moved, and one the tempo parted and brought back has lost its own.
  With *Automation follows edits* on, the box moves and the curve under it stays,
  where a drag takes it along. Steps (scene `multitrack`): "tone" Fixed on the
  Beats, then 90 beats a minute: "loud" lies over "comp"; "glide" moved, and the
  crossfade appears. A programming error with one cause: an edit of boxes ends in
  `area::settle` (`crates/clausters-document/src/multitrack/area.rs:777`), which
  keeps the policies, and `beats::retempo`
  (`crates/clausters-document/src/multitrack/beats.rs:41`) ends in `area::stated`.
  The panel, a script and a MIDI import share it. Missing tests, beside `retempo`:
  two boxes that meet, a faster tempo, the fades over the overlap; there and back;
  with the automation following, the points under the box go with it.

- ⬜ **A tempo change moved by its place lands on another bar** *(2026-12-24,
  exploring the tempo of a multitrack)*. A wrong result. Steps (scene `multitrack`):
  90 at the start, 60 at 3:1, and in its *At* `5:1.000`: it lands on 6:1 while the
  status line says 5:1.000. After a ramp the same place typed again and again lands
  on a different one each time, in minutes and seconds too. A design error: a tempo
  stands on a beat and its field is a time in seconds. The host reads what is typed
  through the map as it is
  (`crates/clausters-gui/src/host/elements/number/time.rs:307`) and
  `TempoPanel::beat_at` (`src/tempo_panel.rs:441`) reads the seconds back through
  the map without the change. The roll composes the same panel. Missing test: "5:1"
  through the field's counting asks for beat 16, and the same with a ramp before it.

- ⬜ **A tempo moved onto the first one erases it** *(2026-12-24, exploring the tempo
  of a multitrack)*. Loses the change, which one undo brings back: 40 at 1:1 and 80
  at 3:1, the second moved to 1:1, and only 80 is left; the status line says "At
  1:1.000". The manual says that the first one stays, and the code holds to it only
  where the first is the one moved: `with_tempo` drops whatever stands at the place
  (`crates/clausters-document/src/multitrack/counted.rs:105`). **The question:**
  what a change moved onto another's place does anywhere else, which is written
  nowhere: replaces it and says so, or is refused. Missing test: a tempo moved to
  beat 0.

- ⬜ **A meter lands a bar early with the cursor on a bar, or the panel is left on
  another change** *(2026-12-24, exploring the tempo of a roll)*. A wrong result, in
  the roll and in the multitrack. Steps (scene `notes`): 92 beats a minute, the
  clock to `4:1.000`, *Meter*: it is written at 3:1. With 3/4 at the start and the
  cursor at bar 2, it is written in its place and the change in hand is still the
  first, so the next figure typed changes the whole tune. A programming error with
  one cause: the cursor is a whole sample, which at 92 is up to 1.6e-5 of a beat
  before its bar, and `Axis::beat` (`crates/clausters-editing/src/notes.rs:230`)
  settles a beat within 1e-9, the bar is looked for within 1e-6
  (`crates/clausters-document/src/events/counted.rs:162` and `bar_start` in
  `multitrack/counted.rs`) and `chosen_row` (`src/tempo_panel.rs:204`) compares with
  the cursor and not with the place the meter landed on. The fix belongs where a
  sample is read as a beat. Missing test: at 92, the cursor on the sample of each
  bar from 2 to 9, in both editors: the meter lands on that bar, and is the one
  chosen.

- ⬜ **The tempo and the meters of a sequence are lost by its files and its
  conversions** *(2026-12-24, exploring the tempo of a roll)*. Loses work, with
  nothing said, since both are edited by hand in the roll now:
  - *saved as `.mei`*, the tempo: 92 in a roll of notation opens at 120. `page`
    (`src/notes/file.rs:344`) writes the score read from the sequence, which has no
    place for a tempo no mark says. A design error;
  - *saved as `.mid`*, the meters: `write_smf_with_tempo`
    (`crates/clausters-midi/src/lib.rs:99`) takes none and `midi_file`
    (`src/notes/file.rs:320`) gives none, the score's Export MIDI included. That
    they are not read either is already in "A file is edited in one format and
    written back by rules" (Future directions), whose list of what a save should say
    it drops is to have the tempo too;
  - *converted to MIDI or to events*, the meters: `performed`
    (`crates/clausters-document/src/events/format.rs:203`) drops the whole notation
    of the sequence, where the meters live. A design error;
  - *converted to notation*, the meters: the form opens on 4/4 over a sequence in
    3/4, since it reads `reading.meter` (`src/notes/dialogs.rs:260`) and the panel
    writes the grid, and its one meter then replaces them all. A programming error.

  A ramp written as a step in a MIDI file is the rule, which the manual does not
  say. Missing tests: 3/4, 7/8 and 3/4 come back at their bars from a MIDI file and
  after each conversion; the form opens on the panel's meter, and accepted untouched
  keeps several; a page with a tempo keeps it in its file, or the save says what it
  lost.

- ⬜ **A note written where a tempo mark stands takes the mark away** *(2026-12-24,
  exploring the tempo of a score)*. Loses the mark and the tempo of the score, which
  plays at 120. Steps (scene `score_new`): New, bar 1 pressed, a tempo `Andante 60`
  from the Text palette, then `key n`, `key c`. A tempo set before the music is
  always lost. A design error: a control is said to stand at a point of the music
  (`Control` in `crates/clausters-notation/src/model.rs`) and is held by the id of
  an item, writing a note makes another item, and `prune_spanners` drops what is on
  the one that went (`src/edit.rs:132`, `tuplet.rs:569` there). By the code the
  other texts and the rehearsal marks go the same way. Missing test: a tempo on a
  measure's rest, a note entered there: the mark is on the note.

- ⬜ **After a tempo change the roll's cursor is in two places** *(2026-12-24,
  exploring the tempo of a roll)*. A wrong result: the clock and the line keep the
  sample and the editor the beat, so what is done at the cursor lands elsewhere.
  Steps (scene `notes`): the clock to bar 3, then 60 to 92: the clock says 4:1.267,
  and *Meter* writes at 3:1. A play and a stop bring the clock back and leave the
  line. A programming error: `roll_update` (`src/editing/roll_runs.rs:764`) hands
  the notes over again and does not locate a stopped transport at the cursor's beat.
  Missing test: the cursor at beat 8, a tempo changed, the transport is at beat 8.

- ⬜ **The tempo's panel beside another loses its list and is drawn over it**
  *(2026-12-24, by both explorers of the tempo)*. Blocks the panel until the other
  is closed. Steps (scene `notes`): View > Tempo and Meter, View > History: the list
  of changes is gone and the last fields are drawn over the History; in the
  multitrack the same with the inspector. Not "Panels hidden and shown beside others
  lose or take room" (`crates/clausters-gui/PLAN.md`), since the shares are right. A
  design error: the panel is `fixed()` (`src/tempo_panel.rs:274`), which is for one
  that scrolls by itself where it has to, and only its list does: the buttons and
  the fields under it are taller than half the column. Alone it shows three or four
  changes. Missing test: two panels at the opening size, no widget past its panel
  and a row of the list in sight.

- ⬜ **The `L` of a track's header answers nothing** *(2026-12-24, by two explorers
  of the recording)*. Blocks what the manual gives it for; the entry of the menu
  works. A programming error, two names for one message: the header sends `lanes`
  (`crates/clausters-gui/src/host/elements/multitrack/hand.rs:240`) and the owner
  waits for `show_lanes` (`src/multitrack/editor/gestures.rs:372`). Each side's test
  has its own word. Missing test: a press on the header carried to the owner, or the
  one constant both read, as the arming's.

- ⬜ **A recording whose track is no longer armed is not ended by Record**
  *(2026-12-24, exploring the takes)*. Misleads: the track disarmed while it
  records, `Ctrl+R` is refused with "no track is armed", the round tool is dimmed
  and the recording goes on until the transport stops. An undo of "Add a track"
  while it records does the same. A programming error: the verb begins and ends, and
  only the beginning needs a track (`src/multitrack/editor/picture.rs:102`). **The
  question:** whether disarming ends the recording of that track. Missing test:
  armed, recording, disarmed: `record` is offered and ends it.

- ⬜ **A recording begun with a punch stops the transport at its end** *(2026-12-24,
  by two explorers of the recording)*. Against the manual, which has it play on
  after the punch, and against itself, since a recording begun while it plays does.
  Steps (scene `multitrack`): a punch, the selection let go, `key r ctrl`, and wait.
  A design error: the punch's end is given to the pass and not only to the recording
  (`src/editing/multitrack_recording.rs:290`). Missing test: past the punch's end it
  rolls, and the take has landed.

- ⬜ **A key pressed as a take lands may be refused** *(2026-12-24, exploring the
  takes)*. Rare: a second `Space` a moment after the one that stopped is refused
  with "the data changed since this edit". A design error: the landing changes the
  document with no gesture, and the check of what a message was made over
  (`crates/clausters-editing/src/conversation.rs:231`) is asked of the transport's
  verbs too, which name no data (`src/turn.rs:411` lists what is let through).
  Missing test: a `play` stamped before a landing is carried out.

- ⬜ **A mono track records two channels: the question** *(2026-12-24, exploring the
  first recording of a new multitrack)*. A wrong result: "bass" shows one meter,
  armed too, and its recording is stereo, after which the track is. A track has the
  channels it states, two unless a script says otherwise, which `inputs_of`
  (`crates/clausters-document/src/multitrack/recording.rs:77`) reads, and those of
  its widest region, which it plays and meters. The manual's "as many as its
  channels" does not say which. **The question:** whether a track that names no
  inputs records as wide as it plays. With it, `record_inputs` in both clients says
  that empty records nothing, which is false. Missing test: `inputs_of` over a track
  of one mono region.

- ⬜ **A track lets go of its arming and takes it again by itself** *(2026-12-24,
  exploring the first recording of a new multitrack)*. Misleads, and the next
  `Ctrl+R` records over a track that was protected: record safe on and off, frozen
  and unfrozen, or deleted and brought back by an undo, it is armed again. And the
  first `R` on a track made safe while armed is not refused but answered "off". A
  design error: `armed()` (`src/multitrack/editor/recording.rs:83`) leaves out what
  is not to be recorded on and the set behind it keeps it. Missing test: arm, safe,
  not safe: nothing armed; `R` over a safe track is refused.

- ⬜ **The meter of an input stays where it was when the track is disarmed**
  *(2026-12-24, by most explorers of the recording)*. Misleads: the track seems to
  hear. Record safe and a freeze over an armed track do it too, and the next play
  clears it. A sibling of "What an effect takes away stays on its meter after a
  stop", in another place: `Recorder::hear`
  (`crates/clausters-editing/src/recorder.rs:237`) frees the input's node and fills
  no bus. A programming error. Missing test: an input no longer wanted leaves its
  meter's bus at 0.

  *Found 2026-12-25:* a track armed that is given an instrument, which makes it one of
  notes, does it too; what it records from then on is notes, as it should.

- ⬜ **Nothing says which timebase a track has, or that it is armed or record safe**
  *(2026-12-24, exploring the tempo and the recording)*. Misleads: the entries of
  Timebase, of a track and of a box, *Arm for Recording* and *Record Safe* have no
  check, the inspector says no timebase, and the header of a safe track no more than
  another's, where a frozen one has its mark. A design error with one cause for the
  menus: `MultitrackEditor::actions` (`src/multitrack/editor/picture.rs:12`) says
  which is checked for some verbs and not for these, nor for the automation's modes;
  for the header, `recording_props` (`src/multitrack/editor/recording.rs:108`) sends
  nothing of it. Missing test: with a track held, the reading of each; none checked
  where the tracks held differ.

- ⬜ **The numbers of the tempo's panel are not the ones typed or held**
  *(2026-12-24, by both explorers of the tempo)*. Three things:
  - a place after a bar of 7/8 is rounded in the list, 5:2 for the 5:1.500 of its
    field, and whole beats are written `3:1` or `4:1.000`: `Counted::written`
    (`src/tempo_panel.rs:181`) asks whether the beat is whole from the start and not
    inside its bar. A programming error. Missing test: 4/4, 7/8 from beat 4: beat 15
    is `5:1.500` and beat 7.5 `3:1`;
  - 123.45 typed is 123.5: the step of the field's arrows is also the finest value
    it takes (`BPM_STEP`, line 61), where a file or a script holds any. A design
    error;
  - *Ramp to the next tempo* on the last one is offered with nothing to go to: in
    the roll the status line says it is on, the box stays empty and there is no
    entry; in the multitrack it is ticked, and an entry. The roll reads its changes
    back from the map, which makes a last ramp a step. Missing test: on the last
    tempo the box is dimmed, and both editors give the same rows for the same
    changes.

- ⬜ **Record Inputs takes what it cannot do** *(2026-12-24, exploring the first
  recording of a new multitrack)*. `0` is taken as 1, beside a message that says
  "from 1" (`src/multitrack/editor/timeline_verbs.rs:838`), a programming error. `9`
  is taken with no word and the track arms with a dead meter, only Record saying
  that the device has none; `1,9` records input 1 alone and never says it
  (`inputs_of`, `crates/clausters-document/src/multitrack/recording.rs:84`). A
  document may name the inputs of another device, so that is said where the track is
  armed or recorded. Missing tests: `0` is refused; a recording that leaves an input
  out says it.

- ⬜ **An import that is refused leaves its file in the sources** *(2026-12-24,
  exploring the first recording of a new multitrack)*. Onto a folder or a bus' track
  it is refused, and the source stays, used by nothing, written in the file and
  shown at the next refresh. A programming error: the files are made sources before
  they are placed and the refusal takes nothing back (`place_import`,
  `src/editing/multitrack_imports.rs:331`). Missing test: an import onto a folder
  leaves the sources as they were.

- ⬜ **An `I` saved in a file is lit and sounds nothing: the question** *(2026-12-24,
  exploring the first recording of a new multitrack)*. Opened in a session where no
  input was used, the track has its `I` on and neither sound nor meter until some
  track is armed or a monitor changed; in one where an input was open, it sounds at
  once. By the rule of `docs/app-behavior.md` no window opens the input by itself.
  **The question:** whether the saved `I` waits and looks as if it did, or opens the
  input. (`wants_inputs` is asked only of a change,
  `src/editing/multitrack_runs.rs:1191`.)

- ⬜ **A box recorded and moved is written as a trim** *(2026-12-24, exploring the
  takes)*. The history says "Trim a clip" of a move, and the edit is a trim. A
  programming error, of the edit and not of its name: the lengths are compared
  within `f64::EPSILON` (`crates/clausters-document/src/multitrack/picture.rs:809`,
  and the start at 817), and the length of a region some seconds in, an end less a
  start, comes back with more rounding than that. Missing test: a region at
  9.0098958 s of 0.96 s, moved, reads as a `PlaceRegion`.

- ⬜ **The score's meters: six in the menu, and a selection that outlives one**
  *(2026-12-24, exploring the tempo of a score)*. No hand can write 7/8 on a page:
  the menu has 2/4 to 12/8 (`src/score/menu.rs:183`) and there is neither the entry
  of the palette nor the dialog the plan gives the meter, while a roll in notation
  sends its reader there and a script may write any. A gap. And a bar selected
  before a change of its meter keeps the notes it had: four said and transposed
  where the bar highlighted holds two. A programming error: `let_go_measures`
  (`src/score/editor.rs:2343`) runs for measures inserted or taken away and not for
  a meter. Missing test: a measure selected, `set_meter`: the selection is its notes
  now, or none.

- ⬜ **Tempos typed one after another are one step of the history** *(2026-12-24,
  exploring tempo and recording together)*. Misleads: 70, 80 and 90 typed and
  entered in *Beats a minute*, some seconds apart, are one entry, and so are several
  moves by *At*, so one undo takes them all back; the manual and
  `docs/app-behavior.md` ("What was typed is a gesture of its own") say the
  opposite, and the boxes' inspector does as they say. A programming error: the host
  sends the ends of a typed gesture only for a field that declares a parameter
  (`act_of`, `crates/clausters-gui/src/host/concerns/parameters.rs:513`), the
  panel's declare none, and `Gestures::recorded` (`src/parameters.rs:304`) takes
  each value for a notch of the wheel. Missing tests: two values typed in one field
  of the panel are two entries, in the multitrack and in the roll.

- ⬜ **The browser of defs lists the metronome's click** *(2026-12-24, exploring
  tempo and recording together)*. Cosmetic: once the metronome has sounded, *All
  kinds* shows `metronome.click.2`. A programming error: the applications' own defs
  are left out by their prefixes (`defs`,
  `crates/clausters-app-engine/src/held.rs:117`) and the click's has another
  (`crates/clausters-core/src/graphs/metronome.rs:31`). Missing test
  (`tests/defs.rs` there): with the metronome played, the catalog has no def of the
  applications' own.

- ⬜ **What a recording and a tempo do in the cases nobody wrote: the questions**
  *(2026-12-24, by the explorers of both)*. Each does what the code or a rule says
  and surprised somebody:
  - *the pre-roll* counts the bar the cursor is in as a whole one, so from 3:1.062,
    where a press on the ruler lands, it plays six hundredths of a beat
    (`Counts::before`, `crates/clausters-editing/src/metronome.rs:159`, and its
    test). A bar's length before the place, or the start of the bar before when less
    than one is left; the manual says "the bar before the place";
  - *a loop stopped early in a pass* leaves that short pass as the one played, over
    whole ones ("the last one is played");
  - *Record from a pause* begins at the cursor, and Play goes on from the pause;
  - *a track fixed on the beats* moves its boxes with a tempo, and its curves and
    the markers and sections stay in seconds, as the manual says of the boxes alone;
  - *Save As* opens with no name in the multitrack, on purpose, and on its file in
    the audio editor, with a test.

  And the manual is to say that a selection still held bounds the recording, so a
  punch made from one begins there and not at the cursor until it is let go.

  It is to say two things more: that a window a script holds hands its changes back
  to the script and asks nothing when it closes ("A window that holds unsaved work
  says so", `docs/app-behavior.md`), where `files.md` and `applications.md` say that
  every window asks; and that a press on the ruler puts the cursor where it falls,
  snap or not.

  *Found 2026-12-25, exploring the notes recorded on a track:* three more recordings,
  in two sessions, took the pre-roll for dead, since a press on a bar line lands some
  hundredths past it; the same is so of a track of sound.

*What exploring an edit of some of a take's channels, a region of its spectrum and
the notes recorded turned up (2026-12-25, a build of `c2208c5ee`, without a screen).
Each was reported by one agent and reproduced by another from a fresh session; the
scenes are those of the `app-exploration` skill, and the lines cited are that
build's. What is of the host, of the server and of the document is in their own
plans.*

- ⬜ **A paste past the end of the take, on a channel after the first, writes
  silence** *(2026-12-25, checking the edits of one channel)*. Loses work: the
  status says Paste, the take grows, the cursor moves, and what was pasted is not
  there. Steps (scene `audio`): the right channel chosen by its ruler, a stretch
  swept and copied, `key End`, `key v ctrl`; in the file saved the new seconds are
  zero in both channels, where the same on the left has them, as has a paste on the
  right that begins before the end. In a File > New it takes the second channel
  brought in. A programming error: with nothing under the block, `over_channels`
  (`src/audio/renders.rs:411`) makes a channel left out as the first of what is
  pasted times zero, a second reader of a stream that has one ("The rings have one
  reader at a time", `crates/clausters-server/src/dsp/fed.rs`), so it hits whenever a
  channel left out comes before the first one chosen. Missing test
  (`crates/clausters-app-engine/tests/renders.rs`, beside
  `an_edit_of_a_channel_leaves_the_others_as_they_were`): an empty list under it and
  the second channel chosen, asserting the samples; the application's own test reads
  the length alone.

- ⬜ **A fill of exactly what is missing does nothing, and says it did**
  *(2026-12-25, by two explorers)*. A wrong result. A dropout of 40 ms selected at
  its edges is still some 20 dB below the sound beside it, and a click with 10 ms
  round it keeps its whole height; the status names the command and there is a step
  to undo. With some 10 ms more on each side the dropout is filled within 1 dB, at
  the window of 1024 the panel starts with, and at 4096 it wants more. Steps (scene
  `audio_noises`): a time selection from 29.699 to 29.741, Process > Fill Region From
  Around It. A fill frees the columns centred in the region, and a window centred
  just outside still holds the silence or the click and is taken as true (`Cells::of`,
  `crates/clausters-core/src/dsp/spectral.rs`): the region has to take in half a
  window more on each side, as `docs/schemas.md` says and the manual, which offers
  the fill "for a click, a cough or a dropout", does not. A design error of the
  application: `edit_region` (`src/audio/editor/region.rs`) has the span and the
  window, and neither widens the one, shortens the other nor refuses. Missing test: a
  gap selected exactly and filled is within 3 dB of its two sides. The manual is to
  say as well that a cough over held notes wants a long window: with the one the
  panel starts with their harmonics come back 17 dB lower, and with 4096 one or two.

- ⬜ **A wheel moved in an earlier pass of the loop is lost** *(2026-12-25, exploring
  the recording into a roll)*. Loses work. Steps (scene `notes_vel`): a range swept on
  the ruler, `key l`, `key r ctrl`, `play c1=20@0.2 c1=40@0.6 84@0.1:0.2`, `wait 3`,
  `key r ctrl` in the second pass: the note is there and no lane of the wheel. With
  the wheel alone the recording is refused with "nothing was played", which is false.
  A design error: `laid` (`src/notes/recorded.rs:101`) takes the pass the recording
  ends in, even when nothing moved in it, where the manual ("where the last pass
  moved it") and `docs/decisions/apps.md` read as well as the last pass that moved
  it, which loses nothing. A track of notes keeps each pass in a lane, by the code.
  Missing test: two passes with the wheel in the first alone, and the lane has it.

- ⬜ **A wheel recorded over a curve drawn by hand makes a second lane of the same
  name** *(2026-12-25, exploring the recording into a roll)*. A wrong result: both
  are written, mixed on one channel of the file, and both play. Steps: File > New,
  some notes, Edit > Curves > Add Modulation Curve, `key Home`, `key r ctrl`, `play
  c1=100@0.4 c1=20@1.2 72@0.1:0.3`, `wait 2.2`, `key r ctrl`: two tabs "CC 1 ch 1". A
  programming error: `write_over` (`src/notes/recorded.rs:121`) finds the lane by the
  equality of its target's JSON, and the menu writes the channel as `0.0`
  (`crates/clausters-editing/src/notes/lanes.rs:114`) where the reader of MIDI writes
  `0` (`crates/clausters-document/src/events/midi.rs:253`); `lanes.rs` compares the
  kind and the channel, which is the test to use. A script's curve that names no
  channel, which is every one in use, gets a second lane too. Missing test: `laid`
  over a sequence whose curve is `{"cc": 1, "channel": 0.0}`, and over `{"cc": 1}`,
  leaves one lane.

- ⬜ **The pressure of one key is recorded at another time** *(2026-12-25, checking
  the recording into a roll)*. A wrong result: in a sequence at 60 beats a minute a
  poly pressure sent 0.3 and 0.6 s into a note is at 0.6 and 1.2, after its end. A
  channel's bend and pressure are right. A programming error: `laid`
  (`src/notes/recorded.rs:75`) carries a note's start and length through the seconds
  and copies its curves as they are in the file the recording is read from, which has
  two beats a second. Missing test: the pressure of a key in a take laid into a
  sequence at one beat a second; the one of the recording runs at two, where the
  fault does not show.

- ⬜ **The sustain pedal holds no note of the server's instruments** *(2026-12-25,
  exploring the notes recorded on a track)*. A wrong result, by the meter: a note let
  go under the pedal dies at its release, played live and played back. By the code a
  hosted plugin hears the pedal live (`crates/clausters-server/src/plugin.rs:683`)
  and not as what was recorded is played, since a bare controller is given to no
  lane (`curve_control`, `crates/clausters-editing/src/note_curves.rs:46`). A design
  error: the rule that a bare controller drives nothing on a synth was written for a
  modulation, and the pedal is the length of a note; `score.md` says that "the pedal
  holds" and `docs/app-behavior.md` that one written in a roll "is heard at once".
  **The question:** who owns it, the node of voices, which keeps its gates open under
  controller 64, with the player sending it as it plays, or the player, which
  lengthens the notes. Missing tests: a node of voices keeps the gate of a note let
  go under the pedal and closes it with the pedal; a note under a pedal ends with it
  as it is played back; a plugin is given the controller.

- ⬜ **A pedal held as the recording ends is never let go** *(2026-12-25, checking the
  recording into a roll)*. A wrong result: the lane is one point at 127, a file saved
  ends with the pedal down, and over a lane that had points the pedal holds until the
  next of them, notes played with it up among them. Steps (scene `notes_vel`): `key r
  ctrl`, `play c64=127@0.3 60@0.5:0.5`, stopped with it down. `Recording::file`
  (`crates/clausters-server/src/midi/recording.rs`) lets go the keys still down and
  no controller, and the decision of `docs/decisions/time.md` ("What is held is part
  of the take") names the keys alone. **The question:** whether the pedal alone is
  let go at the end, a wheel staying where it is, and whether in a roll the lane goes
  back to the value it had there. Missing test: a take ended with controller 64
  down, over a lane with later points.

- ⬜ **A roll closed while it is armed leaves the MIDI input open** *(2026-12-25,
  checking the recording into a roll)*. Misleads: nothing of the program is armed and
  the desktop shows its port. Steps: `key r ctrl` in a roll, which arms it, a stop,
  File > Close; `Alt+A` before the close lets the port go. A programming error:
  `forget_roll` (`src/editing/roll_runs.rs:855`) keeps the member for the history,
  still armed, and `takes_midi` (`src/editing/multitrack_recording.rs:720`) asks
  every member. Against "The MIDI input is held ... by a track of notes or a roll
  armed or heard" (`docs/app-behavior.md`). Missing test: a roll armed and closed,
  and `takes_midi` is false.

- ⬜ **Arm is not in the roll's Transport menu, and nothing shows a roll armed**
  *(2026-12-25, exploring the recording into a roll)*. Misleads: the manual says
  "`Alt+A`, Transport menu", the status line says "Arm" for both ways, and a recording
  leaves the roll armed. A programming error: `transport::entries`
  (`src/transport.rs:161`) lists `record` and not `arm`, whose check
  `src/notes/editor.rs:796` already answers. Where the window shows it (the round
  tool, the title) is to be decided with "Nothing says which timebase a track has, or
  that it is armed or record safe". Missing test: every verb with a key is in a menu
  of its application.

- ⬜ **A press on the take that plays promotes it again** *(2026-12-25, exploring the
  notes recorded on a track)*. Misleads: with the lanes shown, a click on the box of a
  take that already plays there adds "Promote a take" to the history and marks the
  file as changed, and a double click, made to open its roll, adds two and opens
  nothing. A programming error: `promote`
  (`crates/clausters-document/src/multitrack/comping.rs:45`) writes the lane again
  with new ids and never asks whether it reads that take there already, as
  `play_lane` does (`src/multitrack/timeline_verbs.rs:700`), against "A verb that
  changes nothing says so" (`docs/app-behavior.md`). Missing test, beside
  `a_promoted_span_is_what_the_comp_reads`: the same span promoted again is no edit;
  in the application no entry, and the reason said.

- ⬜ **The audio editor's history names some edits by their verb** *(2026-12-25, by
  two explorers)*. Cosmetic: "Spectral_attenuate", "Spectral_boost",
  "Spectral_erase" and "Spectral_fill", the brush's strokes among them, "Mix" for
  Paste Mixed and "Process" for Apply Process. A programming error: the entry's label
  is the verb's id (`src/audio/editor/region.rs:315`, `gestures.rs:678`,
  `process.rs:114`) and `src/history_list.rs:107` makes its first letter a capital,
  where `verbs::label` has the menu's words. An edit of some channels does not say
  which, which is of "The history's entries do not say what was done". Missing test:
  no label an audio verb records has an underscore, and each is its verb's.

- ⬜ **Edit > Edit Channel does not say which channels are chosen** *(2026-12-25, by
  two explorers)*. Misleads, small: no entry is checked, with twelve channels the one
  chosen may be out of sight, and with the gain curve in hand the menu is the one way
  to choose, since the curve's scale stands where the rulers are, which the manual
  does not say. Fold Channel does not say which are folded either. A design error:
  `channel_entries` (`src/chrome.rs:1163`) makes its entries with no state. Missing
  test: with the second channel chosen its entry is checked and the first's is not.

- ⬜ **A gain curve not applied does not follow a cut or a paste** *(2026-12-25, checking
  the audio editor whole)*. A wrong result: after a stretch before its points is
  deleted, the curve stands at the same clock time, over other sound, with its last
  point past the end of the take, and bending a segment then brings that point back and
  changes another. Steps (scene `audio_studio`): Process > Gain Envelope, a point added
  and drawn down, the entry again to put the curve away, a stretch before the point
  selected, Delete, the curve shown. A design error: what moves the markers with the
  time (`src/audio/editor/gestures.rs:225`) does not ask the curve, and no document says
  what becomes of it. A paste does the same, by the code. Missing test: a cut before a
  point brings it earlier, a paste takes it later, and an undo puts it back.

- ⬜ **Small things the recording and the sources say wrong** *(2026-12-25, by the
  explorers)*. Misleads, little:
  - with no file open, Record is refused with "no track is armed" and not with "no file
    is open": the first reason given to a verb stands, and that one is asked before
    (`src/multitrack/editor/picture.rs:102` and `:211`). A programming error;
  - Sources lists no file of notes, one recorded among them, where the manual says "every
    file the multitrack holds": its rows are the takes' alone (`listed`,
    `src/multitrack/editor/sources_panel.rs:78`). A design error, or a sentence of the
    manual. Missing tests: the reason of Record in a multitrack closed; the rows of one
    that holds a sequence, as decided.

- ⬜ **What an edit of some channels, a region and notes recorded do in the cases
  nobody wrote: the questions** *(2026-12-25, by their explorers)*. Each does what
  the code or a rule says and surprised somebody:
  - *the pencil over a channel left out* draws on it, as `docs/app-behavior.md` says
    ("the pencil draws on the channel it is over"), and so does a sample moved by
    hand, where the manual says that every edit leaves the others as they are; and
    *the brush, the box and the lasso* over a dimmed row act on the row chosen. One
    rule for the four: refused over a dimmed row, or on the row the hand is over;
  - *Paste Mixed* leaves the position cursor where it was, and a paste takes it to
    the end of what it put in, as written of the paste alone, so a second mix adds
    the same over the first (`src/audio/editor/gestures.rs:256`);
  - *Boost Region* raises by 12 dB at first, which the panel shows and the manual does
    not say, and *a save in a depth of integers* cuts what is past full scale and says
    nothing: 14005 samples in the case tried. Whether the save says how many;
  - *a region held while only the waveform is shown* is a selection of time, and
    Delete takes the time away, where a moment before it erased the region
    (`src/audio/editor/region.rs`, by its comment);
  - *notes recorded in a box's roll past the end of the box* are in the sequence and
    outside the box, which does not grow nor say so.

  And the manual is to say four things: that a recording of a wheel takes the place of
  the older points from its first movement up to where the recording stops, and not to
  its last movement; that the tail of an echo applied is cut at the end of the
  selection; that in a file of MIDI a note inside another of the same pitch, which
  playing over a tune makes, comes back with its length and the other's changed about
  (0.8 and 0.6 read as 0.754 and 0.646), since a note's end does not say of which it
  is; and what a window shows while it is armed.

  *Found 2026-12-25, exploring a region heard alone and copied* (a build of `642e4d49b`;
  each seen by its explorer and checked in the code and the documents, not run again):
  - *a time selected with no band* is attenuated, boosted, erased and filled over every
    frequency, and Hear Region Alone and Measure Region refuse it ("select a region of
    the spectrogram"), so a cough or a click needs a box of the whole height to be
    measured. Nothing says why the two are not as the four;
  - *Hear Region Alone stays on with the whole take heard*, as written ("With no region
    selected the take is heard as it is"), when the spectrogram is put away, a time is
    selected or the take is pressed; its check does not say that it has nothing to act
    on;
  - *a mix near the end of the take* drops what does not fit and says only "Paste Mixed"
    (`src/audio/editor/gestures.rs:628`): 2 s of 24.8 were mixed. A paste over chosen
    channels makes the take longer. Whether the mix does, or says what it left out;
  - *an undo of an edit of a region* lets go of the region, as of any selection, and
    `docs/app-behavior.md` says it of a paste alone; a line drawn by hand is to be drawn
    again;
  - *the title's asterisk* is the window's, beside the name of the file shown, which may
    be a saved one, and the list of files marks none. `files.md` does not say so.

- ⬜ **A region processed in a file of its own and mixed back lands a window late**
  *(2026-12-25, exploring a region carried between files)*. A wrong result, with nothing
  said, by the steps the manual gives ("copy it into a new file, process it there and mix
  it back"). Measured in the files saved, with nothing processed: the region comes back
  1024 frames late, 21.3 ms at 48 kHz, and its attacks are doubled; by the rule a window
  of 4096 makes it 85. Steps (scene `audio_studio`): `key 2`, `key s`, `drag 625 255 640
  289`, Edit > Cut, File > New, Edit > Paste, `key a ctrl`, Edit > Copy, the take again,
  Edit > Paste Mixed. Cut and mixed with no file between, it is exact. A design error: how
  many frames come before the region is of the clipboard alone (`copy_alone`,
  `src/audio/editor/alone.rs:235`, and `leading`,
  `crates/clausters-document/src/clipboard.rs:395`), and `paste`
  (`src/audio/editor/gestures.rs:602`) lets go of it, so a copy made in the new file says
  none. This route is also why a process over a region stays refused
  (`docs/history/plans/apps.md`, "A region of the spectrum as a sound of its own"). **The
  question:** whether the part pasted keeps the number, so that a copy of it says it
  again, or a process is done over a region in its place; a marker or the cursor at the
  region's start serves only who uses it. Missing test, beside the ones of `alone.rs`: a
  region cut, pasted into a new file, selected whole, copied and mixed at its start gives
  the take back.

- ⬜ **The whole take is heard as the next region is drawn, with Hear Region Alone on**
  *(2026-12-25, exploring a region heard alone)*. A wrong result, and a loud one: with a
  region at some -36 dB playing alone, the press of the next box takes the meter to -16,
  until there is a box again. Steps (scene `audio_noises`): `key s`, `key 2`, `drag 340 257
  380 274`, Process > Hear Region Alone, `key l`, `key space`, `press 380 160`, `wait 0.7`,
  `move 520 270`, `release 520 270`. Against "the one before heard until then"
  (`docs/app-behavior.md`). A programming error: a press says a selection of no length,
  which lets go of the region at once (`src/audio/editor/gestures.rs:846`), and
  `heard_alone` (`src/audio/editor/alone.rs:283`) asks for a region selected and not
  whether the hand is still sweeping one, as `follow_region` does. Missing test: with the
  switch on and a region rendered, a selection of no length not let go changes nothing of
  what is heard.

- ⬜ **The panel's Hear Region Alone is not dimmed with no region to hear** *(2026-12-25,
  exploring a region heard alone)*. Cosmetic: its entry in the Process menu is dimmed and
  the switch of Spectral edit is not, and refuses. A programming error: the toggle is made
  with its value and no state (`src/audio/spectral.rs:191`). Missing test: the switch is
  dimmed whenever its entry is.
