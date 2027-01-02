# clausters-apps — the applications over the document: the closed tracks

The tracks of [`crates/clausters-apps/PLAN.md`](../../../crates/clausters-apps/PLAN.md) whose every milestone shipped, moved here
whole on 2026-11-12 so that the plan holds what is open. They are the record
of what each track decided and built; a track is not reopened here, and
work that changes what one built is written in the plan.

The entries of the plan's "Found by use" and "Future directions" lists that
were fixed or done are at the end of this file, each moved whole once it was
ticked.

### The turn: an application's takes live on disk

*Opened 2026-10-22 by the user, after successive pastes of a long selection
failed natively with `no reply to /buffer_stitch`.* The audio editor's model
does not reach a file of hours, and the failure showed why: every open file is
read whole into a pool buffer (`/buffer_allocRead`), a copy is made in the
server's memory (`/buffer_gen copy`), and a server that shares its buffers
copies each new join whole into a region a peer maps and summarizes it. So the
cost of an edit grows with the take and its memory with the history; once one
copy passed the client's 5 s, the reply was given up for lost. Making each of
those cheaper (`G44`, the region copied part by part) does not change their
order. The model below replaces it, for the audio editor and the multitrack
alike, and is what the milestones of this section build.

**The model** (decided with the user, 2026-10-22):

- **Two kinds of samples.** A **pool buffer** is finite and short and lives in
  a server's memory: a sampler's samples, an oscillator's table, a stroke
  being drawn. A **file** is any length its format admits (W64, RF64: hours or
  days) and lives on disk, never read whole. An application's takes are files.
- **Segments over either.** A segment list (a part names a source, a frame
  range, its fades and its channel map) is one logic whatever its parts
  name; only where the data is differs. A sampler reads segments of pool
  buffers with random access; an editor and a multitrack read segments of
  files as a stream.
- **An edit is a list.** The audio editor works as the multitrack does: an
  edit is a new segment list over files that never change. Cut, copy, paste, move, undo and redo move no samples at any length,
  and the clipboard holds segments.
- **Two servers, by the kind of work.** The **RT server** plays a list,
  reading the files ahead of the playhead. The **NRT
  server** processes: a gain, a mix, a stroke, an effect, a consolidation each
  read their spans from disk and write a new file in the editor's working
  folder, which the list then names. A render is temporary, and so is the
  folder: what outlives the editor is the file a save consolidates the list
  into (the seventh decision below).
- **Several NRT servers, and the RT server beside them.** A render reads
  files that never change and writes a new one, so renders share no state and
  run on as many NRT instances at once as the cores and the disk allow: two
  files processed at the same time, or a long render split into spans where
  the process keeps no state across them (one with a tail or memory overlaps
  its spans). They finish in any order, and an edit names its render only once
  it is done, which is the coordinator's per-completion wait. The RT server
  goes on playing while they work, and when the render lands the list names
  the new file with no break in what is heard. It
  can also play a render still being written, up to how far it is written
  (the frontier `S20` publishes); the other way round, the RT server records
  and an NRT instance measures what it recorded.
- **The server holds audio functions, not editing.** No command exists for
  one application's verb: an edit's processing is a def rendered offline, so
  `/buffer_gain`, `/buffer_reverse`, `/buffer_mix` and `/buffer_render` go
  (`crates/clausters-server/PLAN.md`, `S23`).
- **Drawing reads the files.** Each file has a peaks file (the CLPK
  format), written once, by a peaks UGen beside the `DiskOut` that writes the
  samples or by an NRT render over an imported file. The host composes a list's
  picture from its parts' peaks and reads a short span of a file when a view
  is zoomed to samples: from disk natively, from OPFS in a page.
- **Memory is bounded by the work in hand, never by a take's length**: the RT
  reader's ring, the NRT's blocks, the window's columns.

**What stays.** The document's `Location::File` and `Location::Segments`, and a
`Part` that already names a source and a range; the segment logic of
`dsp::stitch`, generalized; G44's composition of a join's summary, moved from
the server to `clausters-core`; the host's asking at the drawn level and
placing whole (`G44c`); `DiskIn`'s thread and ring; the NRT session; and, for
pool buffers, `/buffer_stitch`, `/buffer_parts` and `/buffer_peaks`.

**What goes.** Reading a take whole to open it, `/buffer_gen copy` as the
editor's copy, the region copy of a join and its overview, and the four edit
commands above.

**The decisions**, refined with the user on 2026-10-22 after the plan was
written; none is left open:

1. ✅ **Reverse** *(decided 2026-10-22 by the user)*. As an edit it is
   processing, so it is an NRT render like a gain, in `X28`. Reading
   backwards is the RT reader's capability, a playhead that runs backwards,
   and is filed in the server plan's Future directions ("A list reader plays
   backwards"); once it exists, a part read backwards can be the editor's
   optimization of a reverse over a long file.
2. ✅ **Who writes a file's peaks** *(decided 2026-10-22 by the user)*. A
   UGen of its own, beside `DiskOut` and not inside it: each writes its own
   data to its own file. A render or a recording that wants its file drawn
   puts both on the same signal, and an imported file is measured by an NRT
   render of `DiskIn` into the peaks UGen alone. No command is added, and the
   audio is not copied.
3. ✅ **The base bucket of a peaks file on disk** is the one the format
   already has, 256 frames: no decision was needed. With its levels a peaks
   file is about 2.3 % of an f32 file, 3.1 % of a 24-bit one and 4.7 % of a
   16-bit one (a day of 48 kHz stereo is about 0.78 GB of peaks).
4. ✅ **Saving over the file that was opened** *(decided 2026-10-22 by the
   user)*. Undo keeps working after a save. The save renders to a new file
   and replaces the original by a rename; the original's content moves to the
   working folder and is deleted by `O34`'s rule, when nothing names it.
   Another editor editing the same file is concurrent editing, as with two
   desktop applications over one file: when the file changes on disk the
   other is told in the standard way, and nothing is shared between them.
   Two windows of one editor are views of one document and are not this
   case.
5. ✅ **The working folder, and where peaks live** *(decided 2026-10-22 by
   the user)*. The audio editor's working folder is temporary: its renders
   and the peaks of what it opened live there, nothing is written beside the
   user's file, and the folder goes when the editor closes. A render is
   deleted earlier, as soon as no history entry and no clipboard names it.
   The multitrack keeps its peaks, as the field does, beside the files or in
   a tree of their own; which of the two is `X29`'s.
6. ✅ **How the RT reader follows the transport** is not a decision: `S21`
   states it (positioned by the transport, refilled on a locate), and what is
   left, its ring size and how far ahead of a seam it reads, is measured
   there against comping parts a quarter second long from different files.
7. ✅ **The audio editor has no session** *(decided 2026-10-23 by the
   user; superseded the same day by the second turn below, where it had a
   session file per file being worked on, and holding again since that file
   was withdrawn on 2026-10-25)*. Each file is independent: an audio editor edits a file, as a
   text editor does, and a multitrack mixes many files into one, so the two
   are not compatible applications and the audio editor's takes do not live
   in a multitrack's session. Saving with edits half done means nothing
   here; a save consolidates the list into the file.
8. ✅ **The gain envelope has no preview** *(decided 2026-10-23 by the
   user)*. Drawing a preview of an envelope means a processed picture of
   the take, and over hours of multichannel audio that is not a picture to
   make; the curve is edited over the take and heard once it is applied.
   Its insert, its table and its processed picture went. Hearing an effect
   live before applying it, which a real-time effect allows with nothing
   drawn or with a graph animated as it plays (the spectrum an equalizer
   leaves), is a different thing, filed in Future directions ("An effect
   heard live before it is applied").

**The order**: `S21` and `S22` (`crates/clausters-server/PLAN.md`), `O34`
(`crates/clausters-document/PLAN.md`), `G45` (`crates/clausters-gui/PLAN.md`), then
`X28`, `X29` here, and `S23` last, once nothing calls what it removes. The
turn comes before `X25`, which ports the audio editor's lifecycle to the other
editors and should port this one.

- ✅ **X28 - The audio editor edits files on disk.** *(Replaced by `X30`–`X32` for the application model and by `X25`
  for the remaining lifecycle ports. Closed 2026-11-02: everything below
  is in the tree and measured; the eye and ear passes over the audio editor
  on files are the user's, as every visual check is, and they ran in
  `G44c`'s native pass over long takes (2026-10-28) and in `X25`'s
  cross-application pass.)* After `S21`, `S22`,
  `O34` and `G45`. Opening a file reads its header and its peaks (measured
  once if it has none) and nothing else; every edit is a list; the clipboard
  holds segments; processing (gain, reverse, mix, a stroke,
  an effect) is an NRT render into the working folder; playing is the RT
  server's list reader; saving consolidates the list into a file by an
  NRT render. The editor's shared crate, both
  clients and the standalone host change together; nothing reads a take
  whole. **Acceptance:** on a two-hour stereo file and a synthetic W64 file of
  more than 4 GB, ten successive pastes of an hour each answer in the same
  time as one paste into a two-second take, reading no samples but those
  under the seams' fades; the server's and the host's memory stay flat across the
  ten and across undo and redo; copy and paste between two windows and two
  files move no samples; a gain over an hour is an NRT render whose progress
  is shown and which leaves the RT server playing; two renders over two files
  run on two NRT instances at once and land in either order; a consolidation's file reads back sample
  for sample; a save over the opened file keeps undo working past it, and a
  second editor over that file is told the file changed on disk. The
  example pair `editors/audio_lifecycle` runs as before, natively and in a
  page; by eye and by ear with two windows. *Opened 2026-10-22: done towards it, a page's
  recording at an offset, a list's spectrogram, an offline render in a
  page that reads and writes files (`clients/web/PLAN.md`, Found by use), a
  render step every endpoint carries out, and (2026-10-23) the editor's takes
  as files in both clients: opening reads the header, every verb is a list or
  a render, the clipboard holds segments, a save renders and moves aside the
  file the list reads, and the renders nothing names are deleted. Since
  done: a render's progress on the status bar, the changed-on-disk notice,
  a list replaced while it plays fading into the new one instead of a
  silence (the reader's, for the multitrack; the audio editor edits no file
  that plays, `docs/app-behavior.md`), and the measurement of the edits (`tests/long_takes.rs`, in
  release: ten pastes of an hour into two hours and into 4.8 GB, and their
  undo and redo, answer in 0.05 ms at the median and 0.3 ms at worst, as
  into two seconds, render nothing, and leave the editor's and the server's
  memory where it was), and renders over two files at once: a run that stops
  on a render hands it out, so an edit of another file runs meanwhile and
  the two land in either order, each committed to its own file. Left: the eye
  and ear pass. The session save the acceptance named first was dropped
  (2026-10-23, the seventh decision), and so was the effect previewed live
  and then applied (the eighth).*

- ✅ **X29 - The multitrack and the standalone host read takes from disk.**
  *(Replaced by `X34` for track reading and by `X25` for session lifecycle.
  Closed 2026-11-02, its acceptance met there: hour-long takes open in the
  time of their peaks and a comp of quarter seconds plays with nothing
  starved (`X34`, "Measured"); the session's peaks are kept in its `peaks/`
  (`X34`, "A session opens from its files"); a saved session opens and
  sounds natively, in a page (`multitrack-editor.html?isolated`) and in the
  standalone host (`--session`), and the pair `edit_multitrack` and
  `load_multitrack` runs in both clients (`X25`).)*
  After `X28`. Loading a session (`clausters-editing`, `load.rs`) stops
  reading files into pool buffers and stitching joins in memory: a track
  plays its regions through the RT list reader, and a bounce or a freeze is an
  NRT render into the session's folder. Its peaks are kept, beside the files or
  in a tree of their own (the turn's fifth decision leaves the choice here).
  *Noted by the user, 2026-10-23:* the peaks a measure writes say where
  they go, as a property of the measure: temporary, in the working folder,
  as the audio editor's are, or kept somewhere relative to the file or to
  the multitrack's project, as a multitrack's may be. **Acceptance:** a session of several
  tracks of hour-long takes opens in the time it takes to read their peaks,
  plays from any position, and a comping pass of quarter-second parts plays
  without a click or an underrun; the server's memory does not grow with the
  takes; the multitrack example pair and a saved session open and sound
  natively, in a page and in the standalone host.

## Application state and services

*Opened 2026-10-18 by the user after recurring audio-editor defects exposed
unclear ownership and call ordering. This plan owns the work, including its
host and client adapters; the GUI plan's completed AP track is the precedent,
not a second implementation plan. The checkboxes track the staged migration,
done with `X27`; `docs/architecture.md`, "Application state and services:
implementation contract", is the contract as built.*

**The purpose: one modular application framework.** Applications follow one
consistent design, even if this project remains its only consumer. State,
services, actions, component relationships and lifecycle are composable
modules with explicit contracts. The audio editor is the first composition
that proves them, not a special architecture for the other editors to copy.
An application's options come from capabilities, configuration and domain
operations over its contents; adding an option does not require designing
its own history, clipboard, menu, view synchronization or resource lifecycle.
Domain semantics still need definition when new; their integration into the
application follows the common contracts. Extend a shared contract when a
real capability requires it, with all consumers kept consistent.

**The design.** Compose an application from hierarchical instance state,
scoped services and explicit transitions. `AppState` describes what the
instance holds; an application coordinator processes actions and service
results. Document/View separates edited contents from presentation; Command
and undo contexts keep reversible edits together; a unidirectional update
path and state machines make pending operations explicit; ports and adapters
keep platform I/O outside the shared logic. Build the internal framework
with Rust composition and enums over existing mechanisms, without requiring
an external application framework, inheritance hierarchy or global service
locator. Applications select the modules they need through explicit
dependencies; a single all-purpose state object is not the framework.

**Ownership is not the widget tree.** The application holds open objects,
their presentation state, windows and pending operations. Objects reference
their editing contexts; a context may span several objects and views, and
must not be copied into each window. Each view keeps its own conversation
and stale-event checks. Host-owned navigation and interaction remain the
host's; application-owned state restored per file has an explicit projection
to the host, never a second independently mutable copy. A redraw does not
change the lifetime of edited contents, playback or history.

**Services have scopes, not global instances.** Start from `History` and
`Editing`, `AudioEditorPlayback`, the typed clipboard, and the existing
source, spill and step mechanisms. Audit their contracts before adopting
them as services: reuse does not require retaining defective ownership or
representations. Clipboard contents, storage and resource ownership are
separate responsibilities. A service may serve several applications while
retaining separate state per context, server or object. Pass dependencies
explicitly at construction. Track
resource references from contents, history, clipboard, playback and pending
operations before freeing a source; buffer ids are local to their server.

**History policy is explicit application composition.** Menus and shortcuts
resolve undo/redo to the active document's history, after resolving text-input
editing where applicable. An empty order disables the action; it never falls
back to another document or the application context. Independent audio files
have independent orders, including the initial file. Sharing a service does
not merge orders. An application must explicitly compose a shared context;
scripts may explicitly address that context. Its entries restore their
registered objects even out of focus, updating playback graphs without
starting playback or changing the active document or its view bindings.

**Placement and compatibility.** Application states and coordination live in
`clausters-apps`; reusable projections, playback and step mechanisms stay in
`clausters-editing`; document structures, edit semantics and `History` stay
in `clausters-document`. The crate never links the renderer. Host services
are reached through ports; native/browser shells and language adapters
execute effects and report results. Existing Python/TypeScript `Application`
classes are adapters to reconcile with this design, not a second owner of
application policy. Preserve `edit`'s contract and supported public verbs;
a defective behavior may change under an explicit migration and parity
contract. Compatibility must not freeze a bug into the new design.

**A GuiDef remains an interface definition.** Its running instance can use
services without becoming an audio editor. Neither undo entries nor live
resources are serialized into the widget tree. Persisting authored GuiDefs
and persisting application/session data remain separate contracts.

**Boundaries to settle first.** Saving one audio file, persisting a
multi-file workspace and crash recovery are different contracts. This track
implements the first; it defines what state is transient and records any
proposal for the other two under Future directions, without silently adding
a session format or persistent undo. Applications initially use a supplied
server connection. Launching or supervising different server processes is
outside this track and needs its own ownership/lifecycle design.

**Order and closure.** Take `X15` through `X27` in order, with the audio
editor as the reference through the acceptance gate in `X24`. Port the
proven contracts to other editors only in `X25`, and to simple GuiDef
instances in `X26`. Each implementation lands with every affected endpoint
in the same commit: Python and TypeScript bind the same Rust behavior, and
the standalone host uses it wherever that application is supported. No
milestone adds an unsupported standalone application. Parity, regression
checks and documentation accompany each change; final acceptance does not
postpone them. Concrete type and module names are settled against existing
code in `X15`. The reported bugs motivate tests, not presumed diagnoses.

- ✅ **X15 - Audit ownership, boundaries and governing instructions.** Map
  the audio editor, `Editing`, `closing`, both clients' `Application`, audio
  drivers/outcome handlers, host services and standalone `Owner`. Record
  each state's owner, lifetime, identity, persistence, undo scope and every
  adapter-held projection. Classify the server commands used for samples,
  storage, playback and resource management: semantics, consumers, waits and
  failure behavior. Server buffers store/process samples; clipboard/history
  policy belongs to application services. Identify protocol/ABI gaps before
  adding commands, preferring existing general operations where suitable.
  Reconcile stale `clausters.form`/`FormEditor` skill guidance, the renderer
  versus standalone document owner, and the difference between executing a
  resource operation and owning its policy. Check higher-priority project
  rules before changing guidance. Define transient workspace, file-save and
  recovery boundaries, and preserve `docs/app-behavior.md`'s valid rules.
  **Acceptance:** the architecture has an ownership/service table and action,
  effect and completion contracts; conflicting guidance is corrected at its
  source; an audit names justified reuse, changes and remaining decisions.
  Define the module composition and extension recipe: required contracts,
  optional capabilities and where domain-specific operations attach. Common
  infrastructure neither enumerates application classes to decide which
  edits exist nor grows a separate lifecycle per application option.
  Build regression cases for reported symptoms without claiming reproduction
  or a cause where none was demonstrated. No implementation depends on
  private agent state, a speculative registry or a new process supervisor.
  Contract and audit: `docs/architecture.md`, "Application state and services:
  implementation contract".

- ✅ **X16 - Separate audio files, windows and view relationships.** After
  `X15`, introduce explicit file identities, open-file collection, focus,
  per-file contents/presentation, window bindings and playback association.
  Replace whole-editor swaps and `bind_window`'s copied field list. Define
  each component's observed object, shared axes, dimensions, subscriptions
  and rebinding behavior. Distinguish the viewed file, playing file and
  output infrastructure: allocated bus capacity does not set visible meter
  channels. Settle which signal the meter represents and project its channel
  count accordingly; draw a playhead only over the file whose time it names.
  **Acceptance:** two files restore parts, envelope, selection, cursor,
  layers and history independently; playing A while viewing B preserves A's
  pass without drawing its cursor over B. Mono/stereo/multichannel switches
  show the specified meter shape in both directions. Two windows keep their
  conversations, meters and navigation apart. Rebinding drops old observers;
  redraw retains resources and stale gestures remain refused.

- ✅ **X17 - Compose editing, playback and resource services.** After `X16`,
  pass scoped dependencies explicitly. Generalize history-scope routing out
  of `Editing`'s audio-file bookkeeping while preserving the initial file's
  shared context and additional files' independent orders. Keep the history
  engine and playback implementation where their audited contracts fit.
  Coordinate source retention, budgets and scratch storage through one
  resource mechanism. Contents, history, clipboard, playback and pending
  operations are independent roots; identify a remote resource by server
  instance and local id, including invalidation on reconnect/restart.
  **Acceptance:** a shared context undoes across members in one order;
  independent files select independent orders; no retained source is freed;
  spill/restore and final release work on disk and OPFS. Services work
  without a renderer and two applications do not share transport state.

- ✅ **X18 - Define and implement the clipboard exchange contract.** After
  `X17`, separate immutable copied contents, their storage, resource leases,
  destination compatibility and edit policy. Audit `Content::Samples`,
  `Content::Buffer`, host `Clip`, system-text mirroring and the clients'
  per-server buffer tables; one service owns publication and replacement.
  Define Copy, Cut, Paste and Paste mixed, insertion/selection behavior,
  channel/rate handling, and accepted conversion or refusal paths. Specify
  same-file, cross-file/window and cross-server behavior, including closing
  the origin, replacing clipboard contents and losing a server connection.
  A buffer-backed copy may avoid transferring samples but carries a valid
  server-instance reference and lifetime; its number alone is insufficient.
  Publish a copy only when ready; cut must retain a valid copy before removal
  is committed. Pasting produces destination-owned contents independent of
  later clipboard replacement. Platform text and typed payloads have an
  explicit synchronization policy and do not silently reinterpret each other.
  **Exchange policy:** server-backed publications are scoped to one client
  connection incarnation; cross-connection transfer refuses explicitly.
  Insertion preserves source rate through the existing parts ratio; mixing
  requires matching rates, and both require matching channels. Publications
  outlive source windows; pending readers defer replacement release. New
  external system text stays text, including JSON-looking text. Reconcile
  unused remote publications at the next clipboard action instead of polling;
  at most one otherwise unused publication remains per endpoint. Pasted
  sources keep the destination's existing history budgets and disk/OPFS
  spill/restore path; clipboard ownership is separate from undo ownership.
  **Acceptance:** repeat copy/cut/paste/mix across files and windows, close
  the origin, replace typed contents with external text, vary channels/rates,
  and disconnect/reconnect the server. Every case follows the compatibility
  matrix, succeeds or refuses without data loss, and retains/releases sources
  correctly. Test semantic contents as well as lifetime in both clients.

- ✅ **X19 - Make pending operations and their results explicit.** After
  `X18`, represent opening, sample-producing edits, clipboard publication,
  saving, spilling, restoring and closing with operation identities,
  completions, errors and cleanup. Reuse `Step` waits; define commit points,
  dependencies and queue/refusal rules. A delayed result addresses its
  original object, not the file now in focus; freed/recreated views and
  duplicate replies cannot receive another operation's completion.
  Confirm saved destination and clean checkpoint after successful I/O.
  Content/history identity is separate from the conversation version: undo
  to the saved state is clean, while an edit during save remains dirty.
  **Acceptance:** failed save remains dirty/retryable; failed spill retains
  samples; restore precedes stitch; save-and-close waits for success. Failure
  after partial allocation, cancellation, late and duplicate replies leave
  recoverable contents/history and release resources once. Platform-specific
  scheduling does not decide commit or cleanup policy.

  - ✅ Non-generic shared services, read-only typed preparation and
    per-application operation registries over one resource graph; shared
    completion, repair and history-walk orchestration.
  - ✅ Audio open/add-file, sample edits, clipboard publication, save snapshots
    and spill/restore use prepared deltas; menu/shortcut undo waits for
    confirmation. Retiring sources keep exact cleanup tickets until
    acknowledgement, including after file close.
  - ✅ Headless regression coverage for rejected commits, distinct application
    commit types sharing services, failure/retry, saved revisions,
    original-object routing, invalidation and exactly-once id return in the
    Rust core and both adapters.
  - ✅ Execute lifetime and spill/restore decisions against the native NRT
    endpoint and browser NRT/OPFS, asserting samples after undo, clipboard
    source close and publication replacement.
  - ✅ AudioEditor classifies operation-producing gestures; Editing only
    supplies endpoint-scoped clipboard reads, without a second gesture
    whitelist.
  - ✅ Native delayed-completion review accepted by the user (2026-10-19):
    cut/paste, view replacement before save confirmation, then selection and
    zoom work without a spurious refusal. Playback cursors and viewed-file
    meters were also accepted. Browser visual acceptance is separate.
  - ✅ Native save-and-close script over the existing Python API: a real
    write failure keeps the window open and dirty; retry with delayed I/O
    keeps it open until save confirms, then closes it. Reading the saved WAV
    verifies the edited samples. This tests sequential save/close, without
    adding a dialog or changing ownership of client-held objects.

- ✅ **X20 - Give actions one definition and contextual state.** After
  `X19`, extend the existing `clausters-editing::verbs` and chrome mechanisms
  with target resolution, availability/reason, command/toggle/choice kind,
  checked/value state and pending status. An action is not a history entry:
  play, navigation and dialogs are actions without undoable content edits.
  Menus, tools, shortcuts, the key sheet and script calls invoke the same
  action; the presentation chooses its layout and reads state from it.
  Resolve text-field focus versus edited-content targets explicitly, and
  keep user shortcut overrides and the host's direct bound-control path.
  Apply the history policy above: remove the legacy implicit enrollment of
  an audio editor's initial file in the shared context, preserved in `X17`.
  Shared history must be selected by explicit composition rather than file
  opening order; document actions never fall back to the context's order.
  **Acceptance:** menu/key/script paths resolve the same intended target;
  disabled and checked entries reflect current file, selection and clipboard;
  pending operations update availability; shortcut help matches actual
  bindings. With edits in A and an empty focused B, undo is disabled and A
  stays unchanged, whether A or B was opened first. Explicit shared-context
  undo restores its recorded objects without switching focus or starting
  playback. No menu/button keeps a second copy of application state.

  - ✅ One definition per verb: `verbs` rows carry their kind (command,
    toggle, choice and its group); `ActionState` reads target, availability
    and reason, checked/value and pending, computed on each call
    (`Editing::action_states`, `AudioEditor::actions`) and published as the
    window's `actions` prop by both clients only when it moves.
  - ✅ The host reads that one object: menu lists open with disabled,
    checked and grouped entries; tools draw held or greyed; a key, a tool, a
    menu entry and `/gui_verb` refuse a disabled reading alike. A focused text
    field answers its own editing first, and a paste is read against the
    clipboard's shape, rate and server connection.
  - ✅ An audio editor's first file has an independent order
    (`Editing::open_independent`); `shared_history`/`sharedHistory` composes
    it into the context's order explicitly. Directed tests cover empty B with
    edits in A in both opening orders, across two windows and two files of
    one window, in the Rust core and both clients.
  - ✅ General host rules, for every window: a selection is read from the
    addressed view (`Element::holds_selection`, else its axis), so a reading
    predating a sweep or a pick never refuses; a dialog up keeps every verb
    from what is behind it; a text field keeps its own undo history; a
    window with readings offers no other verb of the host's table, on keys
    or on its key sheet. Readings and their publication live in both
    clients' base `Editor`; the paste destination is tagged by contents kind.
    Other applications' readings are `X25`.
  - ✅ Native and browser eye pass over the `edit_audio` pair: disabled and
    checked entries follow file, selection, clipboard and pending saves; the
    key sheet matches the bindings. First native pass (2026-10-21) found the
    entries below in "Found by use"; the second pass (2026-10-21) accepted
    them, with a delete that removes and is history but copies nothing.

- ✅ **X21 - Consolidate shared visual compositions and file selection.**
  After `X20`, compose existing `forms`, `files`, chrome and shortcut views
  through common contracts. Separate directory/read/write services, chooser
  interaction state and application decisions about opening selected paths.
  Specify filters, multiple selection, pending/error/cancel states, focus,
  dimensions and disposal; a stale directory listing cannot replace the
  directory now being viewed. Reuse the same host component on disk and
  OPFS, with I/O adapters at the platform boundary. Keep musical rulers and
  data views in their existing shared host/domain mechanisms.
  **Acceptance:** the audio editor uses the reusable chooser/forms and
  action-backed menu/key sheet; navigation while loading, cancellation,
  errors, multiple selection and reopening restore only intended state.
  Test the composition in isolation and inside the audio editor, without
  adding a second renderer or an editor-specific file browser.

  - ✅ Three layers with one owner each: the front's listing service answers
    a ticketed `Ask` (disk natively, OPFS in a page); `host::files::Chooser`
    holds the directory, filter, the ask it waits on and the entries or the
    error, and the `files` element only draws it with the table's selection,
    focus and scrolling; the application reads the choice through
    `forms::Dialogs`. Reading a chosen file stays the client's (`openFile`,
    `SoundFile`).
  - ✅ A stale listing replaces nothing: the chooser takes only the answer to
    its current ask, so climbing while a listing is in flight, a re-pathed
    chooser and a window drawn again refuse late answers even for the same
    directory; a freed widget or window takes nothing. Tested on the chooser,
    the element and the host's delivery.
  - ✅ A form field can be the host's chooser (`forms::Spec::chooser`: filter,
    multiple selection, size). `forms::read` reports `Chosen`, `Picked` and
    `Entered`; `forms::Dialogs` holds the ids, the form up, the paths chosen
    and the directory each chooser reopens in. Opening a form lists the
    chooser afresh and focuses it; cancel and accept forget the selection
    and keep the directory; a redraw shows the form up with its values; a
    closed window drops it. Tested with a form of the module's own.
  - ✅ The audio editor's Open form is that chooser field, filtered to what a
    `SoundFile` reads; a pick opens the selection as `OK` does. Its menu and
    key sheet were already action-backed (`X20`). Directed tests cover
    reopen, pick, directory change, redraw and close inside the editor; the
    score editor's forms keep their behavior and move to `Dialogs` in `X25`.
  - ✅ Native eye pass over the `edit_audio` pair's File > Open (2026-10-21):
    filter, keyboard, pick, reopen in the last directory and multiple
    selection accepted. The pass also found File > Close file naming the
    wrong file (fixed) and the rule that an application opens with no file
    and outlives its last, which the audio editor now keeps; the other
    applications are in "Found by use".
  - ✅ Browser eye pass over the same (2026-10-21, with the `X22` pass).

- ✅ **X22 - Centralize audio transitions and effect ordering in Rust.**
  After `X21`, make menu, key and scripted actions enter one coordinator.
  It dispatches edits to `Editing`, updates instance state, orders service
  requests and publishes host corrections. Move policy from Python's `_take`,
  TypeScript's `take` and audio drivers into that shared path; keep socket
  operations, language-object projection and awaiting in adapters. The
  client holds a handle to the application and does not assemble its internal
  lifecycle. Service results re-enter the coordinator to determine next work.
  Reuse the existing generic `application::walks::finish` and `WalkHost`;
  do not introduce a second participant-routing abstraction. Consolidate the
  remaining common repair construction and finish/walk finalization in the
  runtime. Keep domain command decoding, completion decoration and JSON
  projection in the application adapters; file length is not the boundary.
  **Acceptance:** shared action/completion traces produce equal state and
  semantic effect order through both clients and supported host adapters;
  readiness precedes reload, preview reattachment follows restructure, and
  release follows the last dependent effect. Adapters contain no duplicate
  focus/playback/clipboard/close policy; `edit` and supported verbs work.

  - ✅ **The coordinator** (`editing::audio_session`): one per audio member of
    `Editing`, owning that member's `AudioEditorPlayback` (a client no
    longer holds one), the transport facts a script and a hand share (span,
    loop switch, paused) and a stack of runs, so an operation started while
    another run waits (a release that stores, a walk that restores) is a run
    of its own. One door, `audio`: `do` starts a run, `run` and `result`
    resume it; the call carries the server's id spaces, which the playback
    allocates from.
  - ✅ **The effect vocabulary**, answered in order: run steps on the
    server, set props, publish the window drawn again, echo an answer, put a
    document on the clipboard, release a lease, release freed and stored
    takes, project a binding, the dirty flag or the layers onto the language
    object, tell a locate, close the window. A run stops on an **await**
    whose result re-enters it: whether the transport rolls, the files read
    into buffers, an operation's batch, a history step carried out. A failed
    await resumes the run that asked for it; with no handler for the
    failure, the run ends with its error and the adapter raises it.
  - ✅ Ported into it, in Python's order (the reference): event, action and
    member-verb outcomes; focus, close and restructure; sound, meter and
    transport corrections; playback updates and the preview; play, pass,
    follow and cue; new and opened files; clipboard publication and the cut
    continuation; the operation loop with repair; the transport verbs.
  - ✅ Both clients interpret the vocabulary and nothing else: sockets,
    awaiting, reading a `SoundFile`, the language objects. Each records the
    effects it performs, and a trace the Rust tests write is replayed by
    both client suites against the same order
    (`clients/web/tests/audio-trace-vectors.json`, written by the Python
    client's run of the script). The trace found the web client answering a
    window undo before the restore it reads had landed.
  - ✅ Common repair construction and finish/walk finalization move into
    `application::runtime`, beside `walks::finish`: `refuse_turn`,
    `refuse_walk`, `finish_walk` and `Repair::echo`.
  - ✅ Native eye and ear pass over the `edit_audio` pair (2026-10-21): play,
    stop, loop, files opened and closed, cut, paste and undo, save.
  - ✅ Browser eye and ear pass over the same (2026-10-21). The pass found
    the entries of 2026-10-21 in `crates/clausters-gui/PLAN.md` and the `crates/clausters-server/PLAN.md` "Found by use": eight tracks, the page's speed and dialogs,
    a stale spectrogram after undo, a long take that distorts, a profiler.

- ✅ **X23 - Define activity, subscriptions and invalidation.** After
  `X22`, connect application activity to existing host demand/tick machinery.
  Define redraw, clock queries, meter/tap subscriptions and preview analysis
  needs for stopped, playing, processing, hidden and closing states. Separate
  visibility from resource lifetime: hiding a view need not stop playback,
  but must not keep unnecessary drawing or data transfers alive. Audit live
  demand and native/browser scheduling before introducing new machinery.
  **Acceptance:** instrument redraws, queries, transfers and pending work;
  a settled static editor has no recurring work without a documented reason.
  Measure CPU against a recorded baseline for stopped/playing, one/many files
  and visible/hidden views. Use deterministic demand tests plus runtime
  profiles, not an arbitrary CPU percentage or a presumed cause of the report.
  Reactivation updates the view, and closing releases subscriptions/timers.

  - ✅ **The audit** found the host's demand machinery sound and three things
    keeping a settled audio editor busy, in both fronts: the meter of a file
    that was not playing still declared its (negative) buses, so the window
    ticked and drew its live layer thirty times a second; every fed window
    drew a frame per tick whether or not a value moved; and a page polled
    `/transport_query` every tick for a transport that stood. A stage's
    canvas in a page never reported leaving the viewport.
  - ✅ **Activity is the host's** (`crates/clausters-gui/src/host/activity.rs`), one
    rule for both fronts: a window ticks for named reasons (animated, fed,
    playhead, recording, fetching, timer, edge scroll, read-back, node tree,
    MIDI); an element's `tick` answers whether what it shows changed, and a
    tick draws only what moved; a meter that reads no bus declares nothing;
    a transport's pushes say when it rolls, so a playhead over a stopped one
    is watched only for a moment after a push. The application states map
    onto the meter's bus and the playhead the coordinator already corrects
    (`docs/architecture.md`, "Activity: what an open application keeps
    doing"); no client or application schedules a timer.
  - ✅ **Hidden and closing**: an occluded native window and a canvas out of
    view or in a background tab are not ticked, read back or queried for,
    and draw whole when seen; playback goes on. Closing releases the window's
    demand and counters.
  - ✅ **Instrumented** with `/gui_activity` (`host.activity(id)`,
    `editor.activity()` in both clients): ticks, frames by kind and time,
    queries, download bytes, streams, visibility and the reasons in force.
    Deterministic tests drive the editor's own window through the host:
    stopped asks for nothing, playing for its meter and transport, a locate
    is watched briefly, closing forgets.
  - ✅ **Measured against a baseline** (2026-10-21, one 10 s stereo take,
    6 s windows, two runs each). Native host: stopped 1.2% of a core to
    0.0% (no tick, no frame), with one file or four; playing 5.0-5.3% before
    and after (thirty ticks and live-layer frames a second: the meter and
    the play cursor). Page, headless on a software adapter: stopped 3.3% to
    0.3-0.6% and no `/transport_query` (thirty a second before); playing
    about 65% before and after, the page's drawing cost already filed in
    `crates/clausters-gui/PLAN.md`; scrolled away 0.3%. The server's idle cost per
    open file did not move and is filed in the `crates/clausters-server/PLAN.md`, "Found by
    use".
  - ✅ Native eye pass over the `edit_audio` pair (2026-10-21): play, stop,
    loop and locate draw as before, and the activity log read stopped
    windows settle to nothing within two seconds. A covered or minimized
    window was not reported hidden: the windowing library the host uses
    reports occlusion on X11 but never on Wayland, where the pass ran. Filed
    in `crates/clausters-gui/PLAN.md`, "Found by use".
  - ✅ Browser eye pass over the same (2026-10-21): the page behaves as the
    native window, and a tab put in the background or an editor scrolled
    away comes back drawn and still playing.

- ✅ **X24 - Accept the audio editor as the reference application.** After
  `X23`, close the audio lifecycle before migrating another editor. Remove
  superseded audio orchestration and state mirrors. Replay shared traces with
  fake services that delay, fail and reorder completions; use the real server
  to verify edited samples, copy/paste/mix, undo/redo, save and spill/restore.
  **Acceptance:** paired examples cover two windows, multiple files, playback
  across focus changes, meter channel changes, independent/shared history,
  clipboard lifetime/type changes, failed save, edit-during-save and close
  during pending work. Check demand/CPU as well as data correctness. Run
  affected Rust, binding and client checks, native/browser gates and docs;
  inspect the paired examples by eye and playback by ear with refreshed
  native artifacts. An outstanding manual gate prevents reference acceptance.

  - ✅ **Superseded orchestration and mirrors removed.** The editor's JSON
    door lost the verbs the operations replaced -- `save` (which marked a
    file clean before its write), `open`, `apply`, `kept`, `acknowledge`,
    `preview` and a duplicated `binding` arm; a window's save only names the
    destination of the operation it becomes. A stored take always carries its
    spill operation, and both clients lost the spill path without one. The
    coordinator keeps no span or loop switch of its own (they are the focused
    file's), and `dirty` is read from the editor in both clients instead of
    projected by a `dirty` effect.
  - ✅ **Fake services that delay, fail and reorder.** The coordinator's tests
    hold, fail and reorder awaits: an edit while a save's write is out, a
    refused write and its retry, two files' completions in the other order, a
    duplicate completion, a close while a write is out, a cut whose copy is
    refused. Both clients replay one shared fault trace (`faults` in
    `audio-trace-vectors.json`) with a server that refuses and is slow,
    comparing each step's effects and what it leaves.
  - ✅ **The real server.** `tests/audio_coordinator.rs` plays a client of the
    coordinator against an offline server: cut, paste, mix, undo and redo
    read back as samples, a save read back from its WAV, a refused write and
    its retry, a history on disk read back for undo and redo.
  - ✅ **The paired examples** `editors/audio_lifecycle` (`.py`, `.html`):
    two windows, several files, playback across a change of focus, the
    meter's channels, independent and shared history, the clipboard's
    lifetime and a change of type, a refused save, a save then an edit, a
    save then a close, and what each window costs. The scripted steps were
    run against the refreshed native artifacts and in headless Chrome, with
    the same states step by step. The walk found and fixed: a script's or a
    menu's cut, copy and delete refused over a selection set on the take's
    pane, and a paste with no pointer lost in a page whose window fetches
    nothing; a page's window left on an old version after a shared undo
    restored another window's file, refusing its next gesture; and a page's
    `/buffer_write` making the directory a native server refuses.
  - ✅ **Native eye and ear pass** over `editors/audio_lifecycle.py`, by the
    user (2026-10-22): every step as the example says. It found a window
    looping a selection spinning a core on empty frames (fixed) and a paste
    refused in silence when another program's text replaced the copy
    (filed below, in "Found by use").
  - ✅ **Browser eye and ear pass** over `editors/audio-lifecycle.html`, by
    the user (2026-10-22): every step as the example says, once a closed
    window's canvas left the page (fixed). It also found an edit of a short
    take shown about 1.6 s late in a page (`crates/clausters-gui/PLAN.md`, Found by
    use). A write too short for a hand to edit through is checked by the
    fault traces, not by either pass.

- ✅ **X25 - Port the proven lifecycle to the other existing editors.** After
  `X24`, compose multitrack, notes, points and score editors with the same
  contracts, retaining domain-specific state and verbs. Preserve external
  client objects and standalone `Owner` session data. Closing a view does
  not free an object the client retains; the last holder with unsaved work
  follows the common save/discard/cancel rule. Keep notation optional.
  **Acceptance:** roll and symbolic-score views over one sequence share
  edits/history with separate conversations; standalone save/close uses the
  same completion rules; shared actions, forms and clipboard compatibility
  follow the same mechanisms without inventing domain conversions. A points
  editor requires no audio-only service; the common layer builds without
  notation. Each port passes its affected example pair before the next one.
  Demonstrate a second real application through Editing with its typed
  runtime over the same Services, including failure/repair and history walks,
  without copying audio lifecycle orchestration. The synthetic distinct-commit
  runtime test proves service sharing, not this integration acceptance.
  Each editor is a composition of the established modules, with its domain
  adapters and configuration identified. A missing general capability
  extends the shared contract rather than introducing a private mechanism.

  The port runs on the host applications of `X30`–`X34`; both clients are
  handlers. Adapt an existing mechanism, add a real consumer, then remove
  the replaced path. Preserve `docs/app-behavior.md`. The following parts
  are separate review boundaries; this milestone stays open until their
  automated and manual acceptance is complete.

  - ✅ **Common coordination, then the multitrack consumer.** Keep
    non-generic `Services` and each application's `Runtime<Commit, Outcome>`.
    Extract preparation, dispatch, confirmation, refusal, repair and release
    from audio without moving its commands, deltas, playback or result
    decoration. Reuse `Application`, `WalkHost` and `walks::finish`.
    Decode JSON at the client door, use typed calls within the process.
    Identify session opens and source measurements by operation and original
    session; a late response cannot modify a replacement. Save through the
    same confirmation protocol and a general storage operation over disk or
    OPFS. Keep `Editing::start`, `land`, `query` and the application driver;
    results go to their originating runtime, never to handler-owned policy.
    **Acceptance:** unchanged audio traces/results; a real multitrack
    operation over the same services with a distinct delta covers partial
    failure, repair, cancellation, duplicate completion and
    invalidation. Undo/redo uses common coordination and preserves order on
    failure. Prove isolated builds with and without `notation`.
    - ✅ Extract common preparation and turn settlement before changing
      multitrack behavior; audio keeps its result shape and domain decisions.
    - ✅ Integrate typed multitrack operations, storage and history walks;
      retire the replaced routes after the real consumer passes.
      - ✅ Session open/measurement/save and history use their own typed
        runtime over the shared services; verify fault traces, storage
        read-back on disk/OPFS, and both client handlers.
      - ✅ Decode the remaining multitrack action and handle requests at the
        boundary and replace internal JSON dispatch with typed calls.

  - ✅ **Each editor opened on its own is a unit of editing** *(decided
    with the user, 2026-10-30, reviewing this milestone's first branch: one
    `clausters.Session` opens as many editing units as it asks for, each
    window a different thing to its user (two multitracks' sessions, two
    rolls over different sequences, later two plots), and the same
    session in two windows is one session with several views, not two)*.
    The unit is the open document, not the window: an audio editor's window
    holds several files, and a multitrack's session is drawn by its window
    and by the rolls opened from its boxes. No type is added for it and the
    word "session" is not stretched to name it: in a client it is the
    handler `edit()` answers, in the application a member with an order of
    its own. A host multitrack joined the context's one shared order, so
    an undo in one window undid the last edit of another, and a roll's key
    (`sequence:{source}`) named one structure under two multitracks. A
    session now has its own order unless `sharedHistory` composes it, and a
    roll joins its multitrack's order (`Editing::join_view`,
    `open_notes_in`). Opening a document already open in the same host
    brings its window forward: `edit()` already does in both clients;
    the host's own opens (File > Open, `/gui_app_open`, `--session`) are
    part of the file lifecycle below.

  - ✅ **The multitrack's file lifecycle.** Distinguish no session, a new
    session with no path, and a saved session; an empty multitrack is open.
    Open without a session and keep chrome/forms after closing the last.
    Content verbs refuse with `no file is open` without choosing another
    history. Add New/Open/Close file through chrome and `Dialogs`, keeping
    Save/Save as and read-only behavior. Change the one active binding
    explicitly. A save confirms its captured content revision; subsequent
    edits stay dirty and failure preserves path, contents and retry.
    Save/discard/cancel follows retention: unbinding a window does not free
    the client's object or retarget its handles. Preserve opening over a
    supplied `Multitrack`, a session file and standalone.
    **Acceptance:** empty open, New/Open, read/save failure, save-and-close
    and last-session close on disk and OPFS; read saved sessions and source
    references back. Run and review `edit_multitrack` and `load_multitrack`
    in both clients before the next port.
    - ✅ One session file per window. The first branch kept every session
      a window had left as a retained object the client could go on
      editing through the window (object addressing on `query` and `do`,
      every retained session on `/gui_closed`). It is withdrawn: when a
      window lets go of its session, the session's order closes with it,
      the client that opened the window is handed what the window left it
      as (`/gui_app_released`) and settles its object as a close settles
      it, and the window goes on as the host's own, asking before a close
      loses work. The `snapshot` a handler opens over again stays: it is
      one session's. *Done 2026-10-30.*
    - ✅ A document already open in another window of the host is not
      opened twice. The context answers which window holds a session file
      (`Editing::window_holding_file`, the same file however its path
      is written); an in-window open of it (the door's `open`, which the
      window's File > Open will call) refuses and brings that window
      forward, and so does the host's own open. A client's
      `/gui_app_open` of it is answered that window, which it holds from
      then on when no client did, and is refused naming the window when
      another client holds it. `--session` opens the host's first window,
      so it finds nothing; it goes through the same open. *Done
      2026-10-30.*
    - ✅ Wire the empty host opening and New/Open/Close file chrome and dialogs,
      including holder-aware save/discard/cancel and confirmed deferred closes.
      Preserve all three opening paths and verify disk/OPFS read-back.
      The File menu has New session, Open session... (an Open form of the
      shared mechanism, its chooser showing session files) and Close
      session, read as window verbs that are never stale. One change of
      session (`Editing::change_file`) serves the menu, the door's verbs
      and the handlers' `new_file`/`open_file`/`close_file` (`newFile`,
      `openFile`, `closeFile`). A window the host holds alone asks with the
      close form, which now remembers what it is up for; its Save defers
      the change (or the close) to the confirmed write and drops it when
      the session moved meanwhile. A change tells the window the version
      it draws, so a gesture after it is not refused as overtaken.
      `--session` takes no file for an empty host, and the read-only of a
      session opened without `--save-to` stays with that session. A form's
      events reach an empty window. Disk read-back is the host's test
      (`an_empty_multitrack_opens_a_session_from_its_file_menu`), OPFS the
      applications' page (`tests/app-window.html`: an empty window opens a
      stored session, and a second one is refused). *Done 2026-10-30.*
    - ✅ Refresh artifacts and finish the automatic example-pair acceptance
      after the complete binding path is in place. The installed client
      and its binaries refreshed; `edit_multitrack` and `load_multitrack`
      run to their end against a headless host (`[gui] headless`), and the
      pair audit finds the two languages' calls the same. Both describe
      the File menu. *Done 2026-10-30.*

  - ✅ **Roll review and points port.** Review roll actions, clipboard,
    history, conversations, close and invalidation. Extend its existing host
    application to share a sequence with a host-executed symbolic score.
    Keep MIDI/Hz axes, view-local selection and supported playback targets;
    shared contents/history do not merge transports or conversations.
    Compose points with chrome, action definitions/readings and `Dialogs`
    where required, editing the client's curve without adding file verbs.
    Require only its capabilities: `sample_rate` does not require an engine,
    device or playback. Use existing clipboard compatibility and explain
    incompatibility without conversions.
    **Acceptance:** two views share edits/history with independent selection
    and conversations; close/reopen retains the object; points runs without
    audio services. Run and review `edit_notes` and `edit_env` separately in
    both clients before proceeding.
    *Done 2026-10-31.* The review found a host roll's File > Close did
    nothing, since its coordinator never read the close a turn asks for, and
    a roll outliving the session its multitrack let go, drawing and walking
    what no window held; a session let go now takes its rolls and its order
    with it (`Histories::close_order`, also when the window is forgotten).
    Points has its menu bar (`chrome::App::Points`, no tools) and readings
    for every window verb, what a curve does not do refused with why, and
    runs in a context with no engine. Both clients publish an editor's
    readings as its window opens. Sharing a sequence with the host-executed
    symbolic score is the score's own part below.

  - **Where a symbolic score executes** *(decided with the user, 2026-10-31;
    `docs/decisions.md`, "A symbolic score executes in the host")*: in the
    host's application, its engraver with it, and both clients are handlers,
    as for the multitrack. Natively the host links libverovio; in a page the
    application's thread asks an engraver worker synchronously, over the shared
    memory as it asks the file worker, and verovio loads on first use. A host
    with no engraver refuses the open and says why. The parts below run in this
    order:
    - ✅ The application: a score member through `Editing::start`, its
      playback the roll's, and `AppKind::Score` on the application's thread.
      `/gui_app_open score` opens it, natively, with a handler's verbs, its file
      and File > Close through the door; a file a window holds is not opened
      twice, and a build with no engraver refuses it. *Done 2026-10-31.*
    - ✅ The door and both handlers: `/gui_app_open score` and `notes`, the
      client's `Score` and `EventSequence` remote handles while a window holds
      them. The roll came too, since a roll and a page over one sequence are
      one `Editing` (`docs/decisions.md`). `over` opens a view beside a window
      showing a sequence, one undo order with a transport, a selection and a
      conversation each; a close hands back what it leaves; Python reads the
      window's at each read and a page holds a copy it follows, as a
      multitrack's does. Until the engraver worker lands a page's host refuses
      a score, saying why. *Done 2026-10-31.*
    - ✅ The page's engraver worker, which also gives a page's multitrack its
      boxes as pages. The pinned verovio in a worker (`apps-engraver.ts`) the
      application's thread asks synchronously over the shared memory, fetched
      the first time it is asked. *Done 2026-10-31.*
    - ✅ Standalone on the same application, the replaced paths removed:
      `--score` opens `AppKind::Score` over its file, its Save where
      `--save-to` says, and plays on the application's engine rather than
      through a player beside an on-demand session. `document::Owner`, the
      host's own score editor and its playback went. *Done 2026-10-31.*

  - ✅ **Symbolic score: actions and execution.** *Done 2026-10-31*: execution
    is the host's, in the parts above, and a window reads its actions
    (`ScoreEditor::actions`, read by `action_states`). Its menu bar, tools and
    palettes keep their own composition, since no reading is lost and their
    layout is preserved; a roll and a page over one sequence are tested
    through the door in both views. Compose shared chrome
    and action readings, preserving tools, palettes, keys and layout. Menu,
    keyboard, tools and client calls use the same actions. Move coordination
    and playback into the host application, reusing notes playback and
    existing rules. Extend application doors; clients retain public verbs as
    handlers. Register roll/page over one sequence in one `Editing` under one
    structure identity. Reuse multitrack remote handles, preserving object
    identity and the web client's documented asynchronous adaptation.
    **Acceptance:** extend `a_roll_and_a_page_over_one_sequence_are_one_order`
    for edits and undo/redo from both views, separate conversations, stale
    events, close/reopen, and the host route through both handlers. Run and
    review the `notation/score_editor` pair before the next part.

  - ✅ **Symbolic score: dialogs.** *Done 2026-10-31*: the score's window
    holds a `forms::Dialogs`, and a window drawn again now shows the form
    that was up, including a question of a dialog several forms share (the
    mechanism draws a page as the form up, not the one naming the page). Move
    `forms::Spec` forms into `forms::Dialogs`, removing duplicate
    open/value/accept/cancel state. Preserve content, semantics, modality,
    focus, redraw restoration and rejection of late answers. **Acceptance:**
    run and review the `notation/score_editor` pair before the next part.

  - ✅ **Symbolic score: MEI files and standalone.** *Done 2026-10-31*:
    `score::operations` puts Save and Close file on the shared runtime, its
    settling walk shared with the multitrack (`settle_operation`). A window
    opened over nothing has no document, and `--score` takes no file. Save
    confirms the prepared revision before what waits for it. **New and Open are
    not edits** (changed on the user's word, 2026-10-31, from this entry's
    "keep their history contracts"): which document a window holds has no
    history, in any application, so they replace the document and its order, by
    the rule `closing::change_file` shares with the multitrack; only a script's
    `Score.load(mei)` stays an entry. Distinguish no
    document from a new symbolic score, with one active document per window.
    Use common runtime open/save/checkpoint/close. Read or engraving failure
    leaves the current document intact. Close file explicitly unbinds. Save writes the
    prepared revision and confirms it before a pending close proceeds.
    Adapt standalone to the same application while preserving `Owner` data
    and responsibilities; remove replaced coordination and playback from
    clients and standalone. **Acceptance:** read back saved MEI and contents;
    run and review the `notation/score_editor` pair in both clients.

  - ✅ **Cross-application verification and manual acceptance.** Exercise
    delayed, failed and reordered service replies; assert contents, history
    and resource retention as well as effects. Use existing activity and
    playback instrumentation for stopped, hidden and closed windows, with no
    client timers. Run affected suites, bindings/ASCII, fmt, warning-free
    clippy, applicable matrices, wasm gates, docs, Python pyright and web
    build before tests. Refresh native artifacts before manual review. Read
    each Python/web example pair side by side, call by call; ordinary browser
    acceptance is Chrome. Check two windows, time limits, vertical navigation,
    selection, playback, saving and history. Each reviewed part commits its
    endpoints, tests, docs and examples together; unresolved findings go at
    the end of their owning plan with checkboxes. Close this milestone and
    remove its ROADMAP entry only after every acceptance passes.
    *Automatic part done 2026-10-31.* Fault traces cover each application and
    three of them at once (`saves_of_different_applications_land_each_on_its_own`,
    the score's slow, failed, late and invalidated stores, the audio close form
    end to end on a real host); stopped and closed windows of every application
    ask for nothing (`a_stopped_or_closed_window_of_any_application_asks_for_nothing`),
    and a hidden one streams nothing (`components.html`); every application's file
    verbs run against the real host from both clients; the affected pairs were read
    call by call and run to their end. What it found is fixed: a save over a file
    on another filesystem than the working folder failed, a second move that did
    not land left the original in that folder, a stored document was not written
    whole, a refused operation's corrections never reached its window, the audio
    close form stayed up through the write where the others go down, and File >
    Close on a multitrack with no session was refused.
    *Manual part closed 2026-11-01, by the user's decision.* The multitrack, the
    notes editor and its page, the curve and the score editor were gone through
    by eye and ear in their windows, the audio editor's having been accepted in
    `X24`; the feature matrix is the user's. What it found is fixed, each in its
    commit: a tool holding the keys, a click not letting go of a time range, a
    control and the curve over its parameter disagreeing, a window not told the
    version a script's edit moved it to, a page over a sequence not playing that
    sequence, a curve window out of step with its script, a window's handle
    hanging the encoder on File > Close, a combobox keeping the keys, a box under
    its text, and the note a locate lands on not sounding on an engine the
    application holds. Left open at the end of their plans: this file's "A
    multitrack's window does not say whether its session is unsaved" and "A new
    session's first Save or track failed once in the eye pass", and
    `crates/clausters-gui/PLAN.md`'s "A pass can play with no play cursor until a frame
    happens to come" and "A control's size does not follow what it says, in a row
    or across one".

  Out of scope: new notation operations, domain conversions, the roll's
  pending recording, new session formats and persistent recovery. The second
  real application is the multitrack; symbolic scores execute in the host
  while preserving shared objects and views.

- ✅ **X26 - Use scoped services from simple GuiDef instances.** After
  `X25`, provide the lightweight instance context for synthesis panels
  without editor state. Before parameter undo, define its owner/baseline,
  gesture coalescing, bound-target identity, external/MIDI changes, missing
  targets and what reversing a live parameter means. Use the ordinary binding
  path; widget value and server parameter cannot become two undo targets.
  Ordinary GuiDefs remain valid without history; compatible subtree redraws
  retain instance services. Wire extensions land with reference and clients.
  **Acceptance:** one paired panel example exercises opt-in undo and the
  shared clipboard; instances stay independent, a drag is one entry and
  external updates/target loss follow the specified policy. Loading an
  authored GuiDef starts a fresh runtime context without silently restoring
  previous session resources or history. No new server process is launched.

  **The decisions** *(taken 2026-11-02 with the user; `docs/decisions.md`,
  "A live parameter's undo writes the value it had")*. What exists under
  them: a `/gui_bind` sends a widget's value straight to the server or to
  another widget, the script out of the loop (`host::bind`); a binding to a
  node's control is read back every 200 ms, leaving alone the widget a hand
  holds and the field the keyboard is in, and stops at the node's
  `/node_end` (`host::readback`); `undo` and `redo` on a plain window are
  reported to its owner, the host holding no history (`docs/gui-protocol.md`,
  the events table); the host-wide clipboard is the document crate's typed
  one (`host::clipboard`); and the orders are `application::Histories` over
  `clausters_document::history::History`, which the host links already.

  - ✅ **The owner, and how a window asks for it.** A window's `history:
    true` gives that instance an order of its own, kept by the host (the
    document crate's `History`, one per window, not a second history type),
    since a binding never passes through the script that would otherwise
    keep it. With it, the host performs `undo` and `redo` on
    that window instead of reporting them; a script asks for them through
    the door it already has, `/gui_verb id undo`. Without it nothing
    changes. Two instances are two orders; composing several into one is
    not offered until a use asks for it.
  - ✅ **The baseline.** An entry holds the value the target had when the
    gesture began, as the widget showed it, and the value it left. No state
    is read from the server to make one.
  - ✅ **A gesture is one entry.** A hold, from press to release, is one
    entry however many values it sent. A run of wheel or key steps on one
    control is one entry while it stays the order's newest and no other
    target, undo or redo comes between, as a run of typing is one step of a
    field. A text field keeps its own history while it holds the focus
    (`docs/app-behavior.md`); what it changed from focus to blur is one
    entry of the instance. A command (a button, a click) is never an entry.
  - ✅ **The target is the parameter, never the widget.** A server binding's
    target is its address and prefix (`/node_set 1001 freq`: the node's
    control), the key the read-back already matches replies by, so two
    widgets bound to one control are one target and a widget and its server
    parameter are never two. A widget bound to a widget is its own target,
    and its binding applies the walked value to the other as a hand's change
    would. An unbound control is its own target too; walking it delivers
    the `/gui_event` a hand would, so the script cannot tell the two apart.
  - ✅ **A walk writes the stored value, absolute.** An undo writes the
    entry's first value and a redo its second, through the widget's
    ordinary delivery (its binding, or its event), whatever the parameter
    holds by then. Another writer that keeps driving it (an automation, a
    bus, a controller) takes it back on its next write, as the field's
    convention has it.
  - ✅ **What another writer does is not an entry.** A value that reaches a
    widget by read-back (MIDI through the server, another client, a
    plugin's own window, a bus) or by the script's `/gui_set` makes no
    entry and moves no entry. A recording pass is one entry of the
    application that records it, never of a panel.
  - ✅ **A lost target leaves the order.** At a node's `/node_end` the
    entries naming its controls are dropped; a node later made under the
    same number is another target. So are the entries of a target no widget
    of the instance writes any more (a widget freed, or bound elsewhere),
    since the instance writes only through its widgets.
  - ✅ **The instance lives as long as its window.** A `/gui_def` over the
    open window of the same id keeps its order, and an entry whose target a
    rebuilt widget still writes stays walkable. Freeing the window ends it.
    `/gui_load` of an authored GuiDef, and any new window, start a fresh
    one; `history` is authored, the entries never are.
  - ✅ **The clipboard is the host's one.** Copy on a focused control puts
    its value on the host-wide clipboard as text, which crosses to the
    platform's; paste on a control reads a number from text and is an
    entry. Any other kind held (samples, elements) is refused, naming what
    is held, with no conversion.

  - ✅ The instance's order and the walk, in the host, with its tests.
    *Done 2026-11-02* (`crates/clausters-gui/src/host/panel.rs`, its tests in
    `gestures/panel_tests.rs`): the `history` prop, an entry per hold
    recorded where every value is delivered (`effects::deliver`; a walk
    goes through `route` and records nothing), the run closed at a press, a
    release and a walk, the baseline kept from the def, every set and every
    entry, the walk in the window's verb before its owner is told, the
    target lost at its node's `/node_end` or when no widget writes it, and
    the order kept across a redefinition and dropped with the window. The
    prop's reference is in `docs/gui-protocol.md`.
  - ✅ What the first part left. *Done 2026-11-02*: a run of wheel or key
    steps is one entry until another target comes between or the keys
    leave the control, and a text field's typing is one entry from focus to
    blur, a press that moves its caret included (the run closes as the
    focus leaves, in `Host::focus` and `Host::clear_focus`), each with its
    test.
  - ✅ The clipboard on controls. *Done 2026-11-02*: copy and paste on a
    focused `knob`, `slider` or `number` (`elements/control.rs`, shared by
    the three), the paste one entry of a window's order and closed off from
    the runs around it, other kinds refused naming them; the reference is in
    `docs/gui-protocol.md`, "The clipboard, and who may read what".
  - ✅ A load starts a fresh instance. *Done 2026-11-02*: `/gui_load` drops
    the order of the window it reopens before defining it, so loading over
    the open window of its id restores the authored `history` and none of
    the hand's entries (`host::wire`, with its test).
  - ✅ The `history` prop in `docs/gui-protocol.md` and both clients'
    builders, the paired panel example and the books. *Done 2026-11-02*:
    `view(history=...)` and `view({ history })`, their sweep vectors, the
    pair `panels/undo.py` and `panels/undo.html` (two bound panels: a drag,
    a field bound to the knob's control, a script's set, the shared
    clipboard, a synth freed), and a section in each client's GUI chapter.

- ✅ **X27 - Finish cross-application validation and documentation.** After
  `X26`, check there is one owner and one policy implementation per contract,
  and remove remaining obsolete coordination. Complete the architecture,
  behavior rules, binding table and affected user docs; curate non-obvious
  decisions and keep unresolved designs at the end of their owning plan.
  **Acceptance:** relevant crate tests, fmt/clippy, feature/wasm gates, Python
  call-site checks, web build before tests, binding parity and all three
  books pass. Existing examples show equivalent behavior in both clients;
  native/browser visual and audible gates are named and completed where
  applicable. The audit names no required work deferred to private notes;
  no shipped claim rests solely on automated checks.
  The developer guide explains how to compose an application and add an
  action, view or service capability using the existing contracts. Verify
  that an additional option in a migrated editor requires no new lifecycle
  orchestration in clients or application-specific shared infrastructure.

  *Done 2026-11-02.* The audit found one contract with two owners left: the
  clients still carried the clipboard-exchange and resource-cleanup
  adapters of the time the audio editor ran in them, reached through six
  verbs of the context's JSON door, though the host's application had
  called both typed since the coordinator moved there. They and the verbs
  are removed. `docs/architecture.md` now states the contract as built: who
  owns each state and service (one row each), every regression scenario of
  the audit with the test that checks it, what stays outside (the two
  Future directions entries on workspaces and recovery), and a guide to
  composing an application and adding an action, a view or a service
  capability, checked against the spectrogram settings added to the audio
  editor after its migration (application crate and the handlers' door
  only). `docs/bindings.md` no longer lists the removed verbs. The two
  "Found by use" entries left to this milestone are fixed: the clients'
  walk of steps refuses the file steps only the application carries out,
  and the audio editor and the multitrack are `HostedEditor`s in both
  clients. No required work is left outside the plans.

## The project: a work folder

*Opened 2026-12-04 by the user, from "A def a client sent does not sound in an
application's engine" (Found by use): a def is kept in one store for the whole
machine, so a file that names one depends on a folder it does not travel with,
and two works overwrite each other's defs. Copies of the defs inside each
document were proposed and set aside for a folder that holds the work.*

**A project is a folder with a `clausters-project.json`.** It is a work folder
as a code editor's is: navigable, with subfolders, and the base relative paths
are read from. It belongs to no application. A project of one script is
complete, and a sound file, a roll, a score, a multitrack and a script are
files in it at the same level: the project registers none of them. It is no
document either: it has no undo, no save and no window state, and it is what is
on the disk.

```
my_project/
  clausters-project.json   required: what makes the folder a project
  clausters.toml           optional: the configuration, as in any folder

  defs/              fixed names: programs make them at the first write
    synthdefs/ faustdefs/ graphdefs/ plugindefs/ guidefs/
  audio/             copies imported and compressed files decoded
  sequences/         the sequences a multitrack writes
  peaks/             measured again when missing
  midi.json          the server's MIDI bindings
  boot.json          the graphs that start with the server

  piece.py           everything else is named and placed by the user:
  src/ multitrack/ score/ roll/ render/
```

**What was decided with the user** *(2026-12-04)*:

- **No way of working that exists changes.** With no project, a new document
  asks for no folder, a script uses the user's store and a multitrack writes
  beside its file, as now. A `clausters.toml` goes on being configuration
  alone: its folder is no project, and its defs go where they went.
- **The project repeats part of the user's data folder and goes first**, as the
  project's `clausters.toml` goes over the user's `config.toml`. What is the
  user's and not the work's stays the user's: the recent files, the window
  sizes, the working folders in the cache.
- **Only the folders programs write have fixed names.** Everything else is the
  user's to arrange, and nothing looks for `src/` or `score/`.
- **What has to be renamed for the concept is renamed**: "session" names the
  clients' `Session` and no file, and `project` names the folder and no method.

**What follows from it, decided here**:

- **One project per process.** The applications of a host share an engine, so
  they share the project's defs, and no def is renamed per document. Two
  projects are two hosts.
- **Which project a process is in** has one rule, in the core: the folder named
  (`--project`, a client's argument), else `$CLAUSTERS_PROJECT`, else the
  nearest folder with a `clausters-project.json` walking up from where the
  process starts: the folder of the file a program is launched over, else the
  working directory. `--no-project` is none. The configuration's project layer
  is searched from the same start, so the two never disagree about where they
  are.
- **The project has a file of its own, and it is JSON** *(the user proposed the
  file, replacing a `[project]` table in `clausters.toml`)*. `clausters.toml`
  is the user's, and no program writes it (`docs/configuration.md`); a project
  is made by a program, which would have had to edit a file with somebody's
  comments. The folder is a project because the file is there, so a typing
  error in the configuration never sends a def to another store. JSON, as
  everything programs write here is (`recent.json`, `midi.json`), and TOML what
  a person does. It holds `{"format": 1}` and what a later milestone needs; a
  key it does not know is kept, and one that cannot be read is said and is a
  project all the same. No window state goes in it: that is the user's.
- **`--data-dir` names the one data folder there is**, with no layer, as now
  (bundles and tests depend on it). `[server].data_dir` and
  `$CLAUSTERS_DATA_DIR` name the **user's** layer, under the project's, as
  `$CLAUSTERS_CONFIG` names the user's configuration.

The order is the one below, except that `X52` needs only `X46`, and `X50` needs
nothing.

- ✅ **X46 - The names: a session is a running one, and a project is a
  folder.** "Session" names three things: the clients' `Session` (a server, its
  clocks and its random context, in memory), a multitrack's file and the code
  editor's interpreter. The file is the one whose name is wrong. No behavior
  changes but the last point.
  - **`SessionFile` becomes `DocumentFile`**: the envelope any application's
    file is written in, in the crate and in both clients, with its module
    (`clausters_document::session`, `_session_file`, `session-file.ts`), its
    version (`DOCUMENT_FORMAT`) and the C ABI's and wasm's symbols.
  - **`MultitrackSession` becomes `MultitrackFile`**, and the prose says "a
    multitrack's file" and "the multitrack's folder" where it said the
    session's: the books, `docs/app-behavior.md`, `docs/verbs.md`, the menus
    and the dialogs (the kind of file is "Multitrack"). `Session` and the code
    editor's interactive session keep theirs.
  - **The JSON does not change**: its keys, `"lifetime": "session"` included,
    are the format's words, and every file written opens as it did. The wire's
    (`query: "session"`, the snapshot's key) are renamed with their two ends.
  - **The history's `project(structure, payload)` becomes
    `apply_payload` / `applyPayload`**, in `Domain`, in `Score` and in what
    `UndoHistory` asks of an applier. It writes a payload onto a structure and
    projects nothing; `apply` alone is taken by `Score.apply(op)`. The crates'
    `Projection`, what a view is given of a structure, is a projection and
    stays.
  - **A `DocumentFile` is written with its application named.** One built with
    no metadata is written today as the multitrack's, and opens as an empty
    multitrack: the default is for reading files older than the field. Writing
    one that names none is refused, saying so.
  - The entry of `docs/decisions/project.md` that named `SessionFile` gets a
    successor, and the aliases are not kept.

  **Acceptance:** no public name of either client and no page of a book calls a
  file a session; the suites pass with their names changed and nothing else;
  the files of the fixtures open and are written back equal.

- ✅ **X47 - What a project is, once, in the core.** A module of
  `clausters-core` beside the configuration
  (`formats::project`), which both clients bind.
  - **It answers** which folder is the project of a start (the rule above),
    what a `clausters-project.json` says, and the text that makes a folder one.
  - **The search for `clausters.toml` is written once.** The Python client has
    its own copy of it (`config.find_project_config`), which goes: it asks the
    core, as it does for the user's file.
  - **A relative path in a `clausters.toml` is read from that file's folder.**
    `data_dir` and `font` are read today against the working directory, so a
    program started in a subfolder finds the file and not what it names.
  - **The flags**: `--project <dir>` and `--no-project` in the shared command
    line (`config::cli`), so the server, the host and the code editor take the
    same ones.
  - **The clients**: a module `project` with `Project`: `Project.find(start)`,
    the project or none; `Project.create(folder)`, which makes one, in an empty
    folder or over what it holds, and answers the one there if it is already;
    `root`; and `path(*parts)`, a path in it from wherever the script runs.
    `Session.live`, `Server.boot` and `GuiHost.boot` take `project` for what
    they launch, and it reaches nothing that was already running. In the web
    client the same names, over the disk under node and over the page's storage
    in a page, where there is no working directory and the start is always
    given.
  - **A running host is told its project** by `/gui_project`, answered with the
    folder it is in: what a page and the code editor use, which open a project
    after they started. With work unsaved in the windows it asks as a quit
    does.

  **Acceptance:** the same start gives the same project from the server, the
  host, both clients and the code editor; a folder with only a `clausters.toml`
  gives none; a nested project is the nearest one; making one changes no file
  that was there; `data_dir = "store"` is the same folder from any subfolder.

- ✅ **X48 - The def store reads two layers and writes one.** `server::defstore`
  and the host's `GuiStore`, over one rule in `clausters_core::platform`.
  - **Read**: the project's layer over the user's, by name. A name of the
    project hides that name of the user's whatever its kind, and the hidden one
    is not compiled at all, so two Faust defs of one name never race.
  - **Write**: the project's when there is one, else the user's. A def sent
    again, one whose kind changes and `--prune-defs` touch the layer written
    and never the one under it.
  - **`midi.json` and `boot.json` are read whole from the first layer that has
    one**: a binding is learned against the others, so merging two tables gives
    one nobody made.
  - **A folder is made at the first write into it.** Opening a store makes the
    four folders of defs today, which would fill every project that is opened.
  - `--no-persist` reads and writes neither layer, and a `tmp_` def is kept in
    none, as now.

  **Acceptance:** a def sent from a script in the project is in its `defs/` and
  not in the user's; the same name sent outside sounds outside, and the
  project's inside, after a restart of each; a project that sends nothing holds
  its `clausters-project.json` and nothing else; with no project, the store's tests
  pass unedited.

- ✅ **X49 - The applications' engine has the store's defs.** Closes "A def a
  client sent does not sound in an application's engine" (Found by use). The
  engine starts with no store, so a note whose `instrument` is a def of the
  user's is silent in a roll and in a box of notes, except in the code editor,
  whose session plays on that same engine.
  - **The engine opens the store of the host's project**, as a server does: the
    defs are there for every application, the audio editor included, which
    keeps no file that could name them.
  - **A def sent after the engine started is found when it is played.** What a
    play is about to use is looked up by name: one the engine lacks, or whose
    record changed, is read before the play starts, outside the audio thread. A
    script with a server of its own sends its def, the server writes it, and
    the roll plays it. No copy is passed between the client and the host, and
    `Session.live(engine=host)` stays the way to share one engine.
  - **The applications' own defs are never written** to the store, nor replaced
    by a record with their name.
  - **A def that is nowhere is said**, by name, on the window's status line
    when the play starts, in place of the silence.
  - A server that persists nothing, or a remote one, leaves nothing to find:
    that is said in the books, with `def.send()` to the host's engine as the
    way.

  **Acceptance:** a script boots its own server, sends `my_def`, opens a roll
  over a sequence that names it and it sounds, in a roll and in a box of the
  multitrack; sent again with another sound, the next play has it; a name with
  no def is on the status line; the engine's start stays within what it takes
  today with an empty store, and a play with nothing new reads no record.

- ✅ **X50 - A relative path a client sends is the client's.** `Buffer.read`,
  `read_channels`, `read_into` and `write`, and every path an editor's handle
  sends (`open_file`, `save`, `import_audio`, `export`), travel as they were
  typed and are read against the folder the *other* process started in. It
  works while the script launched that process and fails with one already
  running.
  - **Both clients send an absolute path** when the server or the host is on
    this machine, from one function each, used by every command that names a
    file. `buffer.path` and what `save` answers are that path.
  - **A remote server gets the path as typed**, which is a path of its disk,
    and so does an offline score, which is rendered where it is run and would
    otherwise carry one machine's folders.
  - In a page a relative path goes on being read from the storage's root.

  **Acceptance:** with a server and a host started in another folder, a script
  reads, writes, opens and imports by relative paths and each lands in the
  script's; the parity vectors of the scores do not move.

- ✅ **X51 - A multitrack in a project.** Its file describes tracks, regions
  and the mix, and it also owns a folder: the `audio/`, `peaks/` and
  `sequences/` beside it, and the base of its paths. The second is the
  project's when there is one.
  - **Where it writes** is one answer (`multitrack::sources`): the project's
    root when the file is inside the project, else the file's own folder, as
    now. Two multitracks of a project share a take and its peaks. An untitled
    one opened in a project has a place from the start, so an import copies and
    decodes before its first save, which is refused today.
  - **How it names a file**: relative to its own file for everything inside the
    project, with `..` where it takes one, and absolute for what is outside. So
    a project moves whole, and the file opens with no project too. Reading
    already accepts such a path; only writing names everything outside the
    file's folder absolutely. With no project the rule is today's.
  - **A sequence is written over only in `sequences/`.** The rule today is the
    file's own folder, which in a project would reach the user's rolls.
  - **A take's peaks are named by its path in the project**, so a moved project
    measures nothing again. They are named by a hash of the absolute one.
  - The window's save and a client's `MultitrackFile.save` give the same file,
    through the same function, as now.

  **Acceptance:** `multitrack/a.json` and `multitrack/b.json` over
  `audio/take.wav` write one `peaks/`; the project moved to another folder
  opens with every box drawn and sounding and measures nothing; the same file
  opened from outside the project sounds; an edit in a box over `roll/lead.mid`
  leaves that file as it was; a multitrack with no project is saved byte for
  byte as today.

- ✅ **X52 - A sequence of events has a file.** A sequence for the server is the
  one structure an application edits that no standard file says: saved as MIDI
  it loses its `instrument` and every key a note has beyond pitch, time and
  velocity, and only a multitrack's file or a script keeps it. It is also what
  names the defs.
  - **The file is a `DocumentFile` with `"application": "notes"`** and the
    sequence in its contents: the envelope exists for this
    (`docs/decisions/project.md`, "A session file is an envelope"), so there is
    no second format. Its extension is `.json`, told by what it says it is.
  - **The roll opens it and saves a sequence of the `events` format as it**,
    where it writes a Standard MIDI File today. MIDI and notation are written
    as they are, and a conversion to MIDI is still the verb that makes one.
  - **`EventSequence.open` and `save` read and write it** in both clients, by
    the same door (`notes::file`), and `clausters-gui --roll` opens it.
  - **A multitrack's box can be over one**, as over a MIDI file, through the
    same import. A sequence no file holds yet stays inside the multitrack's
    file, as now.
  - The score editor and the audio editor keep their files: MEI and WAV say all
    they edit. The audio editor still has none of its own (`X33`, withdrawn).

  **Acceptance:** a sequence with `instrument`, `pan` and an automation is
  saved from the roll, opened again equal and sounds the same; the file opened
  as a multitrack is refused by name; one written by each client is the same
  bytes.

- ✅ **X53 - The code editor opens a project.** `crates/clausters-editor`, the
  one place where a hand works with the folder. It opens loose files, refuses a
  folder as an argument and runs its session in whatever folder it was started
  from; a script cannot import the module beside it.
  - **Opening**: *Open project...* and *New project...* in File, and a folder on
    the command line. A folder that is no project is asked about once (make it
    one, or cancel). The projects opened are in the host's recent list, and the
    last one is opened again as its files are. *Close project* goes back to
    loose files, which need none.
  - **The folder as a tree**, in a panel of the dock: the host's `files`
    element, extended to show folders open in place, with its tools (new
    folder, rename, delete) and its watching of what changed. It is not a
    second list of files.
  - **A file opens in what edits it**: text in a tab, sound in the audio
    editor, MIDI in the roll, MEI, MusicXML and ABC in the score editor with
    the roll offered, and a `.json` by the application it names. All through
    the same `open_app` a client calls.
  - **The session runs in the project**: its working directory is the root, the
    root is in its import path, and `$CLAUSTERS_PROJECT` is set for what it
    launches. Changing project restarts it, asked as a restart is.
  - **With no project**, running a file puts that file's folder in the import
    path, as Python does with a script. This is a fix and owes nothing to the
    rest.
  - **The host's file dialogs list the project** first among their places and
    start in it when the hand has gone nowhere else in this run: every
    application's Open and Save, in the editor or not.

  **Acceptance:** an empty folder made a project from the window, a script and
  a module written in it, run with a relative path to `audio/`, and its def in
  `defs/`; a double click on each kind of file opens its application; the
  editor closed and opened again is in the project; the editor with no project
  behaves as `docs/app-behavior.md` says today. Checked by script over the
  headless host.

- ✅ **X54 - A project in a page.** A folder of the page's storage, opened by
  its path, with the same content. The host is the same Rust, so `X51`, `X52`
  and the dialogs come with it; what is the page's own is here.
  - **The page's engine keeps defs**, which it does not: only the GuiDefs are
    stored there. The def store reads and writes through
    `clausters_core::platform::files`, which is the disk natively and the
    page's storage in a worker, so there is one store. With no project it keeps
    them at the storage's root, beside the GuiDefs.
  - **`Server.boot` and `Session.embed` take `project`** in the web client, as
    the page's host does since `X47`: until the page's engine keeps defs it
    would say where nothing is written.
  - **Faust defs keep their record and no bitcode**, which a page has none of.
  - **The editor as a page** opens a project of its storage with the same tree,
    and its JavaScript session imports the project's modules, read from the
    storage.
  - **A project goes in and out of the page** by the copies the file manager
    already makes between the disk and the storage, a folder at a time.

  **Acceptance:** the native acceptance of `X48`, `X49` and `X51` in a page, in
  headless Firefox and Chrome; a project copied out of the page opens natively,
  and back.

- ✅ **X55 - The books and the example pair.** Each milestone above documents
  what it changes; this is the chapter that says it whole.
  - A chapter "Projects" in the shared client book: what one is, with one
    script first and the applications after, what is fixed and what is free,
    which def sounds and why, what is the user's. `docs/configuration.md` says
    the two layers of data beside the two of configuration, and `docs/cli.md`
    the flags.
  - `docs/app-behavior.md`: where a file is written and how it is named, in a
    project and out of one. `docs/architecture.md`: the rows for the project
    and for the layers of the store.
  - The example pair `basics/project`: it makes a project in the examples'
    output folder, sends it a def, writes a sequence that names it, and opens
    it by a relative path. The same calls in both clients.

  **Acceptance:** the pair runs, and a reader with only the chapter makes a
  project of one script from a terminal.

## The multitrack editor, whole

*Opened 2026-12-07 by the user, with `crates/clausters-document/PLAN.md`'s
"The multitrack whole: what the field's editors agree on" (`O39`-`O47`),
which holds the standing design these milestones build on: one track over
three relations, a region's facets and the behaviour table, curves by owner
and port, the area and the policies, the area clipboard, the strip and the
solo, effects as defs in one catalog with plugins, routing over the session's
buses, link sets, render as one verb, a region's process list, and the rule
that what is reusable is a module the audio editor uses too. Each milestone
here is the application's half of one there: the verbs both clients' handler
calls, the views, the header and the menus that call them, the manual's
chapter, an example. The multitrack's earlier continuation, `X9`, stays
where it is.*

**The header's names**, taken from the field, so a hand finds what it
expects: the track's number, color and name; **M** Mute, **S** Solo (with
solo safe and exclusive as modifiers), **R** Record arm, **I** Input monitor
(off, auto, on), **A** the automation mode (off, read, touch, latch, write,
trim), Show automation, Show lanes, Lock, Time or beats, Freeze; Volume (a
fader or a field in dB), Pan (its law and mode on the context menu), the
meter, Input and Output selectors, Inserts and Sends indicators, Polarity per
channel, and the width. The inspector beside the tracks shows every facet of
the track or the regions selected and edits several at once, relatively by
default and absolutely with a modifier, as the field does.

- ✅ **X58 - The copy is the regions whole.** With `O39`. Its first step is
  the Found by use entry "A copied box loses everything but where it is",
  closed by that list's rule: the window's copy and paste ask the owner for
  the regions whole (the clipboard's `regions` kind), and the host keeps
  only what is its own (where the block lands, the refusal of a block that
  does not fit). Then:
  - the region's **level** as the top of its fade trapezoid, a vertical grab
    moving its two corners together, the box's samples drawn scaled by it
    (the view's value domain, as the audio editor's vertical zoom);
  - the region's **pan** and **color** (the box tinted with it), and the
    **inspector** over the region's facets, several regions at once
    (View > Inspector, `crate::fields`, which the notes editor's inspector
    is over notes): relatively by default, absolutely with its *Relative*
    switch off; the window tells it which boxes the hand holds (`"marked"`);
  - both clients' `regions` carry the new fields, and `copy` and `paste` on
    the handler are the window's.

  **Acceptance:** a box with fades, a level, a pan, curves and a mute copied
  by the hand and by a script pastes with all of them, in a second window
  too; the level grab is heard; the inspector edits two boxes relatively and
  absolutely; `docs/app-behavior.md` checked with two windows.

- ✅ **X59 - The strip's ports in the header and as curves.** With `O40`.
  The header's Volume, Pan and width with the names above, the track's
  color; a curve lane offers every port of its owner (gain, pan, width,
  mute, and later a send's and an effect's), a toggle curve drawn and edited
  as steps; a region's pan curve beside its gain curve. Both clients name a
  curve by its owner and port.
  - The header carries three dials, volume, pan and width, each over the
    range of the strip's table and each following a curve over its port
    while it plays; the track's color is a strip down the header's edge and
    the tint of its boxes that state none (`colors` names tracks too).
  - The context menu over a track or a box offers *Add Volume*, *Pan*,
    *Width* and *Mute Curve* for each port it has none over (the `"curve"`
    report, answered by the document's `add_curve`); the window is told
    which port each curve drives (`targets`), and a toggle's lane is a
    `curve` with `steps`: points at off or on, segments held, no bend.
  - Both clients: `Track.pan`, `width`, `color`; `Automation.port`;
    `Curves.add("pan")` (the menu's curve) or with points, and
    `Curves.find(port)`.

  **Acceptance:** a pan curve drawn by the hand and one written by a script
  sound alike; a mute curve can only step; the header's controls and the
  curves agree after an undo.

- ✅ **X60 - The area, and the editing policies.** With `O41`. An **area
  selection** across tracks, over content lanes and curve lanes
  independently, beside the object selection and the time range; the
  policies as the window's settings, passed to every verb:
  **snap** (grid absolute or relative, to region edges, markers, the cursor),
  **ripple** (off, per track, all tracks), **overlap** (layer, replace,
  crossfade), **automation follows**; the **paste modes**; delete time,
  insert time and crop in the Edit menu. A script passes the same policies
  as arguments.
  - The area is the Alt sweep: the host reports the rows it crossed with
    the span (each shown curve a row, as `Stack::shown` counts them) and
    draws the span over those rows; with no box held, Delete, Ctrl+X and
    Ctrl+C go to the owner with no names and act on the area.
  - The policies are window state (`Edit > Ripple`, `Overlap`, `Paste mode`,
    `Automation follows edits`; `View > Relative grid`), read back through
    the `policies` and `grid` calls. **Not saved with the file**, as the
    grid, the snap and the ruler are not: overlap's layer and crossfade are
    the multitrack's own default (`Multitrack.crossfade`, an edit, saved),
    and replace is the window's. Saving a window's settings with its file is
    a Future direction. The old `crossfade` toggle is replaced by the
    overlap choice.
  - Snap reaches region edges, the position cursor and the markers the
    element draws (the multitrack's markers are not on its ruler yet).
  - Both clients: `MultitrackEditor.ripple`, `overlap`, `follows`,
    `paste_mode`, `grid_relative`, `delete_time()`, `insert_time()`,
    `crop()`; on the structure `Area` and `Multitrack.delete`, `insert`,
    `crop`, `copy`, `paste`, each one entry.

  **Acceptance:** each policy is visible in what a verb does, by the hand and
  by a script with the same arguments; an area over two tracks and their
  curves cut and pasted elsewhere; delete time closes a gap across all
  tracks, curves and markers.

- ✅ **X61 - The standard region verbs.** With `O42`. Nudge (by a nudge
  value), spot (to a typed time or to the source's time stamp), duplicate,
  repeat, fill a range, mute, lock, trim to the range or the cursor, slip the
  content, quantize to the grid, align, split at the grid and at transients,
  strip silence, insert silence, reverse, the channel matrix and polarity,
  normalize (writing the level), paste attributes (chosen facets), propagate,
  replace the source, region groups (group, ungroup, regroup), and link or
  make unique. Each is a verb of the handler in both clients before it is a
  menu entry or a key.

  **Acceptance:** each verb by the hand and by a script, tested; the
  behaviour table's rows hold for each; the manual's chapter lists them with
  their keys.

  **Decided in landing:**
  - The verbs are the document's (`multitrack::regions`); the window's
    **Region** menu, after Track, calls them over the boxes held
    (`multitrack::editor::region_verbs`), and a script sends the same verb
    as the window's event with its numbers in one object (`regions`, `at`,
    `times`, `threshold`...), so the hand and a script are one door. Repeat
    and strip silence ask theirs in a form; a script's call never opens one.
  - **The nudge value** is window state, one grid step where the regions are
    until one is stated (`nudge_value`), as the grid and the snap are.
  - A box of a group is **held with its group**: the window corrects the
    host's selection when one member is taken.
  - **Quantize and a body drag put the snap point on the grid**: the host
    reads each box's from the `snaps` prop, so the quantize stays the
    host's verb.
  - The verbs that read samples (normalize, split at transients, strip
    silence) read the take's **peaks** (`analysis::envelope`), at the
    pyramid's finest level, which the window already has; no step waits on
    a measure.
  - **Insert silence** is `X60`'s insert time over the area; no verb of its
    own. A spot's typed time is the position cursor, as the clock types it.

- ✅ **X62 - The effects: the browser, the chain and the panel.** With `O43`.
  The **browser** over the one catalog, by kind, then tag, with the family
  (SynthDef, FaustDef, GraphDef, plugin) as a filter; the **chain** of a
  track, a region and the master in the header and the inspector (insert,
  remove, move, copy to another track, bypass); the **effect's panel**
  generated from the def's controls, ranges and units; presets; a
  parameter's curve. The browser and the panel are modules the audio
  editor's effects use too (`O43`, the design's point 16), and the Future
  direction "An effect heard live before it is applied" is read with this
  one.

  **Acceptance:** an equalizer and a reverb inserted by the hand on a track
  and on a region and by a script are heard, bypassed without a click, saved
  and reopened; the same browser and panel open from the audio editor.

  **Decided in landing:**
  - **One component, `crate::effects`**, names no application: the
    browser over the catalog the engine reads its store into
    (`HeldEngine::defs`), by kind, tag, family and name; the chain's edits
    (insert, remove, move, bypass, set, settings copied and pasted, a chain
    appended to another); the panel of the effect chosen, each control the
    widget the generic node editor makes of it (`node_editor::widget`), so
    one rule says what a control becomes. A widget reports to the owner,
    which writes the value into the document.
  - **The multitrack's panel is a section of the column right of the
    tracks**, under the inspector when both are shown (View > Effects,
    `Alt+E`), and shows one chain at a time, chosen at its top among the
    master, the tracks and the box held. Every change of a chain is one
    `SetEffects` edit.
  - **A script calls the panel's own verbs** with its numbers in one object
    (`insert_effect`, `remove_effect`, `move_effect`, `bypass_effect`,
    `set_effect`, `copy_effects`, `show_effects`, naming the chain by
    `owner`), and writes `effects` on a `Track`, a `Region` or
    `Multitrack.master`, the same edit; only `effects_panel` is a row of
    the verb table, since the others need what a menu cannot give.
  - **A preset is an effect's settings**: Copy settings and Paste settings
    carry them between effects of one def. Presets kept by name are a
    Future direction below.
  - **The header's inserts move to `X63`**, drawn with the mixer strip's
    inserts column, which the plan says is the same state as the headers.
  - **The audio editor's chain is the Future direction "An effect heard
    live before it is applied"**, which this was read with: what it has to
    settle (how a render takes over from what is heard) is not this
    milestone's, and its acceptance clause moves there with the component
    it will compose.

- ✅ **X63 - The mixer, the routing and the master.** With `O44`. A **mixer
  view** of the strips in columns (input, inserts, sends, pan, fader, meter,
  output, name), the same state as the headers; the **master** as a strip
  and a row, with its meter; **group tracks** made from a send ("new group
  from this send"); sends at their taps in the header and the mixer; the
  **output** and **input** selectors; a **routing view** (sources against
  destinations); **folders** (contain, collapse, default output to a group);
  **solo** modes; and the tracks' group parallel, measured.

  **Acceptance:** the example builds two tracks, a reverb group fed by sends
  and the master, by the hand and by a script, and the two are the same
  session; soloing keeps the return heard; the mixer and the headers agree
  with two windows open.

  **Decided in landing:**
  - **The mixer is a section under the tracks** (`mixer_panel`, View >
    Mixer, `Alt+M`), on a plane that scrolls both ways beside a divider
    (`panels::band`, `panels::Side::Below`): a strip per track of the page
    (eight a page, a choice of pages past that) and the master's last. A
    strip is host widgets the editor composes and corrects, each change one
    edit of the document, so the headers and every window over the
    multitrack follow it: the input and output choices, the effects button
    (it shows the chain in the effects panel), a knob and a tap choice per
    send (four shown), *Add a send...* (a bus, or *New group*), pan, the
    mute, solo and solo safe toggles, a vertical fader and its meter.
  - **The routing view is a grid in the mixer** (`routing_panel`, View >
    Routing, `Alt+R`): the tracks of the page against the master and the
    buses, a cell on where the track reaches that destination, by its
    output or a send. A bus's cell turned on adds a send after the fader;
    turned off it takes the sends and the output there away; the master's
    cannot be turned off, since a track's output goes somewhere.
  - **"New group from this send"** is `new_group`: a bus, a track fed by
    it named for it, and the send turned to it (a new one after the fader
    when none is named), one entry. **A folder** is `make_folder` over the
    tracks named or those of the boxes held: a track above them fed by a
    bus of its own, holding them and routing their outputs. Its collapse
    in the view is a "Found by use" entry.
  - **Solo modes**: the latching solo of the headers, and the window's
    **exclusive solo** (`solo_exclusive`, Track > Exclusive solo), which a
    solo from the headers (their report's payloads rewritten before they
    are applied) and from the mixer both keep. Solo safe is the strip's
    toggle and `solo_safe`.
  - **The verbs** (`add_bus`, `set_output`, `set_input`, `add_send`,
    `set_send`, `remove_send`, `new_group`, `make_folder`, `solo_safe`, and
    the three switches) are the window's, with a script's numbers in one
    object; both clients name them alike (`MultitrackEditor.new_group`,
    `newGroup` ...), and on the structure they are `Multitrack.buses`,
    `add_bus` and the track's `feed`, `output` and `sends`.
  - **The master's meter** reaches the window beside the tracks' (its
    track is `MASTER_METER`), and the `output` query answers its levels.
  - **The tracks' group stays sequential**, measured (`O44`).

- ✅ **X64 - Groups and the VCA.** With `O45`. The groups list, a group's
  attributes, quick links from the selection, a VCA strip in the mixer and
  its row; both clients.

  **Acceptance:** each attribute of a group honoured by the hand and by a
  script; a VCA's fader and curve scale its members.

  **Decided in landing:**
  - **The groups' list is a part of the mixer** (`link_groups`): a row per
    link set with its name, a toggle per thing it shares (*Edit*, *Gain*,
    *Pan*, *Mute*, *Solo*, *Rel*, *On*) and *Remove*; above them, *Group
    the held tracks*, *VCA over the held tracks* and the *Quick link*
    switch. Each change is one edit (`SetLinks`). The Track menu has the
    same three.
  - **The verbs** `make_group`, `set_group`, `remove_group`, `make_vca` and
    the switch `quick_link` (`Alt+L`), named alike in both clients
    (`MultitrackEditor.make_group`, `makeGroup` ...); on the structure,
    `Multitrack.links`, `add_link` and `LinkSet`. A group made from the
    held tracks shares everything, relative, as a quick link does.
  - **A VCA's strip** is its fader, its mute and its solo; its row is the
    track's, where its curve is drawn and edited as any track's gain curve.
  - **The quick link** is kept by the window over the tracks held when it
    is turned on: the window carries its mix on the tracks' edits before
    they are applied, and its selection where it learns what is held.
  - **A script's edit corrects the panels**: the host's resync after one
    asked each widget for its own props, which a panel's widgets answer
    with nothing, so a mixer, an inspector or an effects panel kept what it
    drew before a script moved it. It now takes the editor's resync for
    those, and a script's edit that adds a strip, a send or a group
    composes the window again (`docs/app-behavior.md`).

- ✅ **X65 - Render, and a region's processes.** With `O46`. Freeze and
  unfreeze in the header; render in place, glue, stems and mixdown from the
  File and Edit menus with one dialog over the render's axes; an offline
  process applied to regions, its **list** in the inspector (change one,
  remove one, clear the list). The dialog and the list are modules the audio
  editor's Process menu uses too, which settles its Future directions "A
  process edited in a panel of its own: the gain envelope first" and "The
  audio editor's Edit menu names one entry per kind of edit" where they meet
  this, and is read with them.

  **Acceptance:** each render by the hand and by a script; a frozen track
  plays its render and unfreezes; a process list edited in the middle
  re-renders; the audio editor applies a process through the same module.

  **Decided in landing:**
  - **A render is one operation of the window** (`Command::Render`): File >
    Export > Mixdown... and Stems..., Edit > Glue and Render in place...,
    Process > Render... (the one form over the render's axes), Freeze,
    Unfreeze and Clear the processes, and the header's `F` toggle. What
    lands is one entry of the history; a mixdown or stems change nothing.
  - **A region's processes are a chain of the effects panel**, not of the
    inspector: the panel's chain chooser offers the held box's
    *processes* beside its effects, and the browser, the controls and the
    order are the effects' own. Each change of that chain renders the list
    again (`O46`).
  - **The audio editor's processes reuse the same panel**: Process >
    Processes shows the effects' browser and chain right of the take
    (`effects` and `panels`), and Process > Apply processes renders the
    list in hand over the selection, or the whole take, through
    `render::processing`, one undo step. **The list is window state**, kept
    while the window lives and in no history; what an apply rendered is.
  - **The verbs**, named alike in both clients: `render`, `mixdown`,
    `stems`, `render_in_place`, `glue`, `freeze`, `unfreeze`, `process`
    and `clear_processes` on the multitrack's handler, `process`,
    `show_processes` and `hide_processes` on the audio editor's; on the
    structure, `Region.processes` and `Track.frozen`.
  - **An open is answered once its file is open**: the mixdown opened in
    the audio editor and processed on the next line was refused for the
    open's pending work, so the host now answers `/gui_app_open` after it
    (`docs/app-behavior.md`).

- ✅ **X66 - Takes, time and the rest.** With `O47`. Comping completed
  (promote a span from a lane, move a seam, explode lanes to tracks, collapse
  tracks to lanes, crop to the comp, match alternates); the timebase toggle;
  sections and their chain; the **automation modes** and writing from a
  control moved while the transport rolls (touch, latch, write, trim);
  trim curves and curve regions (independent copies, linked by an edit);
  snapshots and track templates; a loudness meter on the master; a track's
  inputs for recording.

  **Acceptance:** each by the hand and by a script; a touch pass written
  over a curve returns to it on release; a section copied with everything it
  covers.

  **Decided in landing:**
  - **One verb per act, in the Track menu**: Timebase, Automation, Curves,
    Take lanes and Sections submenus, Snapshots, Record inputs..., Save as
    a template... and New track from a template...; each acts on what the
    hand holds (the tracks of the boxes held, the selection's span, the
    position cursor, the curves shown) and a script names it in one object
    (`timeline_verbs`). Each lands as one entry of the history.
  - **The Arrange panel** (View > Arrange) lists the sections, the chain,
    the snapshots and the take lanes of the held box's track, each list
    with buttons that are those verbs over the row chosen; the row chosen
    is the window's. Comping by hand is there and in the menu (*Play the
    next take lane*, *Next alternate*, Alt+T); lanes drawn as rows are a
    Future direction.
  - **Writing automation rides the host's hold of a control**
    (`port_hold`): in a mode that writes and while the transport rolls,
    each value is kept with the transport's position, a pass per control
    (`automation_writing`); touch and trim write as the hand lets go,
    latch and write at the stop, each pass one edit that replaces the span
    it covers. The engine tells where a transport is
    (`HeldEngine::position`).
  - **A panel whose rows move is composed again whatever moved them**:
    the comparison of the panels' layout wraps every run of the
    multitrack, so an undo recomposes a mixer or an Arrange panel too.
  - **The master's loudness is a UGen of the server** (`Lufs`, ITU-R
    BS.1770 over a pair), filled into the master's loudness slot and drawn
    as a meter in LUFS beside its fader, momentary and short-term; a master
    past stereo has none (Future directions).
  - **The verbs**, named alike in both clients: `track_timebase`,
    `automation_mode`, `record_inputs`, `save_template`,
    `add_from_template`, `take_snapshot`, `recall_snapshot`,
    `remove_snapshot`, `add_section`, `copy_section`, `delete_section`,
    `set_chain`, `flatten_chain`, `add_trim`, `coalesce_trims`, the curve
    region verbs, `promote`, `play_lane`, `next_alternate`, `move_seam`,
    `explode_lanes`, `collapse_tracks`, `crop_to_comp` and the
    `arrange_panel` switch.

- ✅ **X67 - Stretch, pitch and resampling: a survey, then two tiers.**
  *(The user, 2026-12-07: the algorithms are the state of the art, read in
  its literature and implemented from it; the best for a render may be unfit
  for real time.)* It takes this plan's Future direction "Time-stretch: an
  edge that changes the material rather than the window" (moved here from
  the GUI plan 2026-10-04), whose questions it answers: the gesture (a
  modifier on the edge), the result (a region property the reader plays in
  real time, and a render in the offline tier), the drawing before a render.
  - **The survey first**, written as the module's own documentation with its
    bibliography: the phase vocoder with phase locking and its
    phase-reconstruction successors, time-domain overlap-add with waveform
    similarity, transient preservation, formant preservation, and
    resampling (windowed sinc, polyphase), each read for quality, cost,
    latency and whether it can locate anywhere.
  - **Two tiers**: a real-time one for a region's reader and an offline one
    for a render, implemented in the server (the one place audio is
    processed), with their server milestones written in
    `crates/clausters-server/PLAN.md` when the survey ends.
  - The region's facets they serve (`O42`): playrate with pitch kept or not,
    pitch, formants kept, and later stretch markers.
  - Modules the audio editor uses too.

  **Acceptance:** the survey's document; a region stretched by its edge is
  heard at pitch in real time and rendered in the offline tier, the render's
  dialog saying which tier it used.

  **Decided in landing:**
  - **The algorithms are the core's, not the server's**
    (`clausters_core::dsp::stretch`, its module documentation the survey):
    since the second turn a region is read by the application's take
    reader (`clausters-app-engine`, `PlacedRead`) through the core's
    region arithmetic, live and in a render alike, so the tiers are a way
    of reading a region and belong there, natively and in a page. The
    server plan's Future direction "A UGen over the stretch tiers" names
    what a server would add (a live input shifted), not needed here.
  - **The real-time tier is WSOLA, planned so it locates anywhere**: the
    grains' slides are planned in blocks of sixteen, each block's chain
    started four grains early from a grain that does not slide, so a frame
    is the same sample whether the transport arrived at it or started
    there; the slides are planned on the channels' sum and every channel
    reads its grains at them. A pitch is the grains read at the pitch's
    speed, linearly, so formants move with it in this tier.
  - **The offline tier is a phase vocoder integrated over the plane** (the
    heap of Prusa and Holighaus, its frequency step the analysis's own
    phase difference between neighbours), each channel's phase kept
    relative to the loudest one's per bin, onsets reset by a rectified
    spectral flux, formants kept by the true envelope, read at the pitch
    by a windowed sinc (`dsp::resample::Sinc`). It runs from the region's
    start in the reader, and starts again when a reader goes back past
    what it holds.
  - **A region's facets** are fields of the region, as `O42`'s are:
    `keep_pitch`, `pitch` (semitones) and `formants`, each with its
    behaviour table row; a region whose pitch is its speed is read as a
    tape exactly as before, so nothing that played sounds different.
  - **The gesture is Ctrl on an edge**, stated to the owner as a `stretch`
    report (a box whose edge moved over the same window reads as a trim),
    which `regions::stretch_to` answers; the box's picture is drawn
    stretched during the drag from its peaks, which is the drawing before
    a render. **The edges carry no drawn mark** (the user, 2026-12-10): the
    plate and arrow at a box's edge are gone, and the pointer's shape says
    what a press there does under the modifiers held -- a trim, a stretch,
    a selection with Alt -- and keeps it while the edge is held.
  - **A stretch is this copy's alone**, as a trim is; a transposition and
    the two switches reach linked copies, as reverse does. A stretch turns
    the pitch kept on; a change of tempo on a region fixed on beats and
    stretched keeps the region's own setting.
  - **The render's form asks how stretched boxes are read**
    (`Render::tier`, real time by default, as heard), and a render that
    read one says which in its progress and in its answer
    (`stretched`); a freeze and a process read as heard.
  - **The hand's controls**: the inspector's Pitch field and its two
    switches; the Region menu's Keep the pitch and Keep the formants. The
    verbs, named alike in both clients: `stretch`, `transpose`,
    `keep_pitch`, `keep_formants`, and the render's `tier`.

## Folders and links: the multitrack's containment and grouping, defined

*Opened 2026-12-11 by the user, after finding that a folder cannot be made
without tracks held, that no track can be put in one afterwards, and that
what a folder is for, beside the mixer's groups, was not clear.* It
continues the archived track "The multitrack editor, whole"
(`docs/history/plans/apps.md`), which made `make_folder` and the groups'
list (`X63`, `X64`). The definition is `docs/decisions/apps.md`, "A folder
contains, a bus track sums, a link shares (2026-12-11)": three relations,
each with one name.

- **A bus track** sums and processes: a track fed by a bus (`add_bus`, a
  send's *New bus*). It is what a console calls a group channel.
- **A folder** contains tracks. Its sum is a switch on it: off, it only
  organizes; on, it is the bus track of its children.
- **A link** shares attributes between tracks and carries no signal: the
  mixer's edit and mix groups, the VCA and the quick link. It stops being
  called a group.

- ✅ **X68 - A folder is a container, and its sum a switch.** *(Done
  2026-12-11: `Track::folder`, `is_folder`, `sums`, `has_strip`;
  `routing::put_in_folder`, `contain_by_place`, `tree_order`, `silenced`;
  the verbs `make_folder` (with `sum`), `set_folder`, `folder_sum`; the
  multitrack's `folder_sums` prop; both clients' members and `Track.folder`.)*
  What the
  field's editors agree on, read in their manuals: a folder is made empty
  or over the tracks held; tracks are put in it and taken out of it by
  dragging their headers and by a verb; its fold hides them; its mute and
  its solo reach every track it holds; selecting it holds them. Its sum is
  the editors' difference (one sums always, one has an organizing kind and
  a routing kind, one turns a folder's sum on and off at any time), and the
  last is the one that keeps both uses in one structure.
  - **The document already holds it**: `Track::children` is the
    containment and `Track::route_children` the sum, through the bus the
    folder is fed by (`routing::output_of`). What changes is what the
    applications let a hand and a script make of it, and that a folder
    that does not sum is no strip: no node, no fader, no meter, no regions,
    only its header, whose mute and solo are its children's.
  - **The verbs**: `make_folder` with no track named and none held makes an
    empty folder (today it refuses); `set_folder`, the tracks named put in
    the folder named, or taken out of any with none named, one entry;
    `folder_sum`, the sum turned on (a bus made, the folder fed by it, the
    children that name no output routed to it) or off (the folder no strip
    again, the bus removed when nothing else reads or writes it), one
    entry. A track put in a summing folder that names no output goes to
    its bus; one that names an output keeps it, and stays in the folder.
  - **The hand**: a header dragged among a folder's tracks puts its track
    in it, and among tracks no folder holds takes it out (decided in
    landing, below); the folder's header shows whether it sums by having a
    strip or not; the Track menu and the header's context menu name the
    same verbs.
  - **What reaches the children**: the folder's mute and solo are applied
    to its children by the routing's rule (`routing::solo_muted` and the
    mute the plan writes), never by copying them onto the children's own
    toggles, so a child's own mute is kept; selecting the folder's header
    holds its tracks. Nested folders reach down, as the fold does.
  - **Both clients**: `MultitrackEditor.make_folder`, `set_folder`,
    `folder_sum` (`makeFolder`, `setFolder`, `folderSum`), and on the
    structure the track's `children` and `route_children` as they are.

  **Acceptance:** an empty folder made, tracks put in it and taken out by
  the verb and by a drag, each one entry undone whole; the sum turned on
  routes the children that name no output to the folder's bus and turned
  off leaves no strip and no bus nothing uses, heard in a render; a
  folder's mute and solo silence its children without changing their
  toggles, nested; the editor's manual and both clients' books say what a
  folder is, against a bus track and a link.

  **Decided in landing:**
  - **A drag puts a track in by where it lands**, not by a zone of the
    folder's header: a row moved (or added) takes the folder whose header
    is the row above it, else the folder that holds the row above it, else
    none (`routing::contain_by_place`, run by `picture::read_rows` on every
    `tracks` report). So the existing header drag is the gesture, out as
    well as in, and a folder dragged carries what it holds, since the rows
    are always in tree order (`routing::tree_order`: each folder followed
    by what it holds). A track dropped right under a folder's last track
    stays in it; dropped under a track no folder holds, it comes out.
  - **A folder made empty is `Track::folder`**, a field of its own: the
    containment alone (`children`) cannot say a folder holds nothing yet.
    A track that holds tracks is a folder whatever the field says, so an
    older file reads as it did.
  - **A folder's mute and solo use the strip's `solo_mute` port**
    (`routing::silenced`: a solo elsewhere, or a folder muted over the
    track), and a folder soloed solos what it holds, as a VCA does.
  - **What the hand holds**: a press on a folder's header holds it with
    every track it holds, and a verb over held tracks moves a folder with
    its tracks rather than each of them (`put_in_folder` leaves a track
    whose folder is a member where it is).
  - **The menus**: Track > *New folder*, *Take out of the folder* and *Sum
    the folder*; the header's menu, *Put in Folder* (a submenu of the
    folders it can go in), *Take Out of* its folder and *Sum the Folder*,
    reported as `"set_folder" <track> <folder>` and `"folder_sum"
    <folder>`; none of them in a multitrack with no folder. A folder made
    by hand does not sum.
  - **No regions on a folder** is not refused yet: a bus track does not
    refuse a box either, and both are one rule, written in Found by use
    ("A box can be placed on a track that plays no regions").

- ✅ **X69 - Links are named apart from the sum.** *(Done 2026-12-11: the
  *Links* tab, `make_link`, `set_link`, `remove_link` with a `link` id, the
  module `links_panel`, both clients' members, `editors/multitrack_links`
  in both clients; a bus track is what the prose calls a track fed by a
  bus.)* The mixer's *Groups*
  tab, its entries and its verbs called a link set a group, and a console
  calls the summing channel a group: the word named two relations at once.
  The structure is already `LinkSet`; the window and the clients take its
  name.
  - The tab is *Links*; its entries *Link the held tracks*, *VCA over the
    held tracks*, *Quick link*; the Track menu the same.
  - The verbs `make_group`, `set_group`, `remove_group` become `make_link`,
    `set_link`, `remove_link`; `make_vca` and `quick_link` keep their
    names. Both clients' members move with them (`make_link`, `makeLink`
    ...), and the old names are removed in the same change.
  - Every page that says "group" for a link set, in the four books, the
    docstrings and the examples, says link; "group" is left for the
    server's node groups and a region group. The verbs' table (`docs/verbs.md`) and the
    example over them (`editors/multitrack_groups`, in both clients where
    it exists) move with the names.

  **Acceptance:** no verb, member, label or page names a link set a group;
  the suites pass with the renamed verbs; the multitrack examples run in
  both clients.

  **Decided in landing:**
  - **A script's id is `link`**, as the verb is (`set_link(link, ...)`,
    `{"link": id}`), and a link made by hand is named `Link 1`, `Link 2`.
  - **A track fed by a bus is a bus track** in every page, docstring and
    comment that called it a group, and "New bus from a send" records its
    edit under that name; the example's variable for one is `returns`.
  - **A region group keeps the word**: `group`, `ungroup`, `regroup` and a
    region's `group` name regions edited as one, a structure of its own,
    and the decision says so.

## Groups, selection and menus: the multitrack as one of a suite

*Opened and closed 2026-12-12 by the user, after an eye pass over groups,
the routing panel and the menus.* It continues the archived track
"Folders and links: the multitrack's containment and grouping, defined",
which made the folder a container with a sum switch (`X68`). The
definition is `docs/decisions/apps.md`, "A group sums, a folder only holds
(2026-12-12)"; the rules are `docs/app-behavior.md`, "A context menu is its
item's", "What is selected is selected by the same keys everywhere" and "A
time range is the ruler's, and is over the whole stack".

- ✅ **X70 - A group sums, a folder only holds.** *(Done 2026-12-12:
  `make_group`, `make_folder` with no `sum`, both clients' `make_group` /
  `makeGroup`; Track > New group; the header's *Put in Group* and *Convert
  to Folder* / *Convert to Group*.)* The container that sums is the one made
  by default and is called a group; one that does not sum is a folder; one
  converts into the other. Groups nest, a group inside one a submix.
- ✅ **X71 - The routing shows where a track is heard.** *(Done 2026-12-12:
  the mixer's output choice and the routing grid read
  `routing::output_of`.)* A track its group sums showed the master as its
  output and lit no cell of the group's bus. Now its output names the
  group's bus and its cell is lit; a press that would send it to the master,
  or take it off the group's bus, while the group sums it is refused with
  the reason (take it out of the group), the same from the grid, the choice
  and `set_output`.
- ✅ **X72 - A context menu is its item's.** *(Done 2026-12-12:
  `Multitrack::context_at`, `Files::context_menu`.)* A box's and a track's
  menus offered a new track and the rows' heights. Now a box's menu is its
  curves; a track's, its curves and its group; the empty panel under the
  last track, *New Track*, *New Group*, *New Folder* and the heights; a file
  list's, over an entry what is done to it and over no entry what is done
  to the folder shown. The code editor's and the post window's menus were
  already their text's.
- ✅ **X73 - One selection's keys, and the time range on the ruler.**
  *(Done 2026-12-12: `boxes::range_to`, the multitrack's and the roll's
  gesture tables, the ruler's.)* A box and a note were added to the
  selection by Alt, a roll's Ctrl made and erased notes, and a time range
  was swept by Alt on the tracks over the rows it crossed. Now Ctrl and a
  click toggles a box or a note, Shift and a click selects the rectangle
  from the selection to it, as the score editor's Shift already did; the
  roll's Alt makes and erases notes; a time range is swept by Shift on the
  ruler and is over every track, those to come included, so the area's
  rows (`stack_rows`, the rows a sweep crossed) are gone.
  - **Decided in landing:** the double click on a track's header no longer
    makes a track (the day before, by the user): tracks are made on the
    empty panel under the last header, by its double click or its menu.
- ✅ **X74 - A group's and a folder's row show the boxes they hold.**
  *(Done 2026-12-12: `multitrack::summary` in the host, replacing
  `parts`.)* A folder's row grouped the boxes of its tracks that overlapped
  in time into parts that moved together, a grouping no rule asked for.
  Now each box is shown there as itself: on a folder's row, its
  **minimap**, a strip in its track's band; on a group's row, its **sum**,
  the box's samples (the box's own view, drawn again over the row and
  veiled), what goes into it. A press there is
  the press on that box (moved in time only, on its own track), with the
  same keys and the same menu, and a sweep across the row takes what it
  crosses.
  - **Decided in landing:** where boxes overlap in time on a group's row,
    a press takes the one of the track whose band it is in, the folder's
    rule, so one hit test serves both.

## X75 — Markers on every time ruler

*(Opened and closed 2026-12-12 by the user, who asked that a marker be a
reusable element, since any application with a ruler may need them; the
host's half is `G75`, `docs/history/plans/gui.md`.)*

- ✅ **X75 - An application states its markers on its ruler, and reads
  them back, one way.** *(Done 2026-12-12.)* The multitrack's projection
  of its markers onto the ruler and the reading of the ruler's `"markers"`
  report into edits were written inside `clausters_editing::multitrack`,
  over the `Multitrack`. They are `clausters_editing::markers` now, over a
  list of markers and an axis rate: `ruler` states them as the strip's
  `time label color` triples, in the order of their times, and `read`
  turns what a hand left on the strip into `Change`s (one put down with a
  fresh id, one renamed, one removed), which the multitrack maps onto its
  own `SetMarker` and `RemoveMarker`. The shared ruler states them
  (`ruler::TimeRuler::mark`), so any application with a time ruler gives
  it its markers in one call and reads the strip's report in another; the
  audio and notes editors, which hold none yet, are entries of the plan's
  Future directions.

## An application's panels: a dock of its own

*Opened 2026-12-13 by the user, from the Future direction it replaces,
designed with the user the same day.* What is today a column of folding
sections beside an application's work (the audio editor's file list,
Spectrogram settings, Processes and Gain envelope; the roll's inspector and
display settings; the score editor's palettes; the multitrack's column and
its mixer) becomes the panels of a dock, as the code editor's windows are,
keeping the fold and the bar's look as it is in a dock today. The same for
every application.

**The result is simpler than what it replaces.** Each application writes
today, by hand, where its panels stand: a column (`panels::column`), the
pair of the work and a column (`panels::beside`), a band under the work
(`panels::band`), and the code that finds the work in its window and wraps
it (the multitrack's `compose_inspector`, the audio editor's, the roll's,
the score editor's). All of that becomes one declaration, the window's dock
and its panels by name, which one element places, folds, closes, moves and
keeps. The track is not done while any application still places a panel
itself, and its last milestone counts what went.

**The design** (the rules every milestone below keeps):

- **Only the applications' panels change behavior.** The host's own dock
  (a `plot` beside the documentation and the post window, the code
  editor's panes) behaves as it does now, checked by the dock's suites
  passing unedited and by captures compared byte for byte.
- **The dock is one element, with one implementation.** Its logic
  (`host::dock::tree`, `Dock`: the layout, its measures, the hand, the
  bar, the fold) already names no window and no device; what ties it to
  `--dock` is that its leaves are whole windows, each drawn into a
  texture and composed (`Composer`). Its leaves become of two kinds: a
  subtree of one window (an application's work and its panels) or a
  whole window (the host's `--dock`, which becomes that element at the
  root). An application declares a dock or not when it is written,
  whatever the host was started with. Two docks, one per kind of leaf,
  are the defect this rules out.
- **A panel is layout, never content.** A panel shows one widget, and
  what that widget is does not make it another kind of panel: the code
  editor's panel shows tabs of documents, the documentation's a browser,
  the post window's its buttons, an application's a form of settings.
  So `clausters_apps::panels` splits along that line: what places a
  panel becomes the dock element's, and every application that calls it
  changes at once; what builds a panel's contents (`parted`, a form in
  parts) stays content, and its fold is the panel's, no longer a
  section's.
- **Two kinds of panel, `beside` and `band`, the same panel otherwise.**
  A `beside` panel takes its place in the layout, and what stands next
  to it gives up the room, as every panel of a dock does: the column
  beside an application's work is this, the dock's own arrangement, so
  the functions `panels::column` and `panels::beside` go. A `band` panel
  takes no room: it is hidden, or shown over the work from an edge, the
  work keeping its size under it. Both have the bar, the tabs and the
  fold, and several panels in one place are tabs of one group. **The
  multitrack's mixer, routing and groups become a `band`**: today they
  are placed under the work, which gives way to them (`panels::band`
  with `Side::Below`, and the rule "A panel under the work is seen at
  its whole height" in `docs/app-behavior.md`), which the user says it
  should never have done; that rule is rewritten when this lands.
- **A panel's kind is its application's** *(the user, 2026-12-13)*. A
  hand moves a panel only among the places of its kind: a `beside` panel
  among the dock's splits and groups, a `band` panel among the tabs of its
  band. No drag turns one kind into the other.
- **A band is as tall as what it shows, and stays until it is hidden**
  *(the user, 2026-12-13)*. Its height is its contents' (the mixer's
  whole height, as today), never more than the work's, and its inner edge
  is a divider a drag moves, kept with the layout. It is hidden by its
  close mark, by its verb or by the View menu; a press on the work beside
  it does not hide it.
- **A panel belongs to its dock and moves only inside it.** The gain
  envelope's panel means nothing in a multitrack or in the code editor.
  Nesting then asks nothing: an application's dock is a container of its
  window, and the host's dock moves whole windows without seeing inside
  them. An application goes elsewhere whole, by its window's `undock`.
- **One header per panel.** A window whose contents are a dock shows no
  bar of its own as a pane of the host's dock. Today a panel of the dock
  always has a bar, which no window turns off: the only panes drawn
  without one are an application's on its own page, whose menu is the
  dock's bar, and the panes along an edge (`dock_edge`), which are no
  panels. The work of an application's dock is no panel either: it has
  no bar, and it neither folds nor closes.
- **The panels fold** through `dock_fold`, with the bar the sections and
  the dock already share (`host/graphics/bar.rs`).
- **Closing is not folding.** Closing the last panel of a column closes
  the column, as closing the code editor's post window or its
  documentation, alone in theirs, does. A folded panel stays, as its
  bar. A closed panel is hidden, not freed: shown again, it comes back
  where it stood.
- **Whether the last open panel of a column folds is a prop of the dock
  element, `dock_fold_last`.** By default it does not (the dock's rule
  today, its fold mark quiet); set, it folds and the room under the bars
  stays empty, which keeps the score editor's palettes as they behave
  today.
- **A panel has a title and a name.** Its `title` is what its bar says,
  and may change; its `name`, the prop every widget already has, is what
  stays: the layout kept with the project (where it stood, folded or
  not, its size), the verbs and the dock's calls read it. Never its
  numeric id, which a window composed again gives anew, and never a name
  made of its title, as a section's kept state is today (`"Processes
  panel"`). Names such as `spectrogram_settings`, `processes`,
  `gain_envelope`, `mixer`.
- **Three verbs over every panel, by its name**: `show_panel`,
  `hide_panel` and `toggle_panel`, the same in both clients and in every
  application, which the View menu's entries call. They replace the
  verbs of one panel each (`show_processes`, `hide_spectrogram_settings`,
  `show_files`...), every caller moved and the old verbs deleted in the
  same change. Whether a panel is shown is the window's state (no
  history), owned by the application: a close mark reports it, and the
  application corrects the window.
- **The panels' layout is kept as the code editor keeps its own.** The
  code editor reads the dock's layout as it quits, renames every pane by
  its role (`clausters_editor::arrangement::rename`), and keeps it in its
  entry of the project (`/gui_keep`, under its key) or in its settings
  outside one, restoring it as it opens (`restore`). An application's
  dock does the same by its panels' names, in what the host already
  keeps of the application's window over the project (the `host` entry's
  `kept`), so the renaming moves to where both read it rather than being
  written again.

**The milestones**, in the order they are taken:

- ✅ **X76 - The dock is one element, with two kinds of leaf.** The
  dock's logic (`host::dock` and `host/dock/`: the tree, its measures, the
  hand, the bar, the fold, the tabs, the pages, the edges) is written once
  for a leaf that is either a subtree of one window or a whole window.
  Only a whole window is drawn into a texture and composed (`Composer`); a
  subtree is laid out in the rectangle the dock measures for it, inside
  its window's own frame. `--dock` (natively, and `GuiBridge.dock` in a
  page) becomes that element at the root, over whole windows. A GuiDef
  declares the element as a `dock` container whose children are its
  leaves: the first is the work (no bar, never folded or closed), the
  others its panels, each with its `name` and `title`, standing `beside`
  the work on the side it names. Its wire is written in
  `docs/gui-protocol.md` and its builder in both clients (`guidef.dock`).
  **Nothing that exists changes behavior.** Acceptance: the dock's suites
  (`host/dock/tests.rs`, the fronts' and the code editor's) pass with no
  test edited; captures from the previous commit built in a worktree and
  from the working tree, driven by the same script on the headless host,
  are equal byte for byte: a `plot` beside the documentation and the
  post window, the code editor's panes, a panel folded, tabs, pages and
  a window undocked; unit tests over a window that declares a dock (its
  leaves' rectangles, a divider dragged, a panel's tab dragged to another
  group, a fold) with no window of the platform; `scripts/check-wasm.sh
  gui` clean. The commit names the module that was considered for the
  subtree leaf and why it was extended rather than written beside.
  *(Done 2026-12-13, with `X77`: `host::dock` moved to the elements' layer
  (its window menus to `host::concerns::dock`, its two composition tests
  to `host/tests/dock.rs`, unedited), `Dock` with `Leaves::{Windows,
  Subtrees}`, an area's origin and a leaf with no bar; `dock::within` (the
  seed, a panel hidden and shown where it stood, the carry across a
  definition by `remember` name, the first lengths); the tree holds it as
  `WidgetKind::Dock` through `widget::docked::Docked`, the layout places
  its leaves, the frame draws its ground, bars and hand, and
  `gestures::dock` hands it the window's hand (a panel's menu in the
  window's popup layer, `Owner::Panel`); a panel's `side`, `w`/`h`,
  `shown`, and `"shown" 0` reported by a close mark. Eleven captures of
  the host's dock equal byte for byte before and after.)*

- ✅ **X77 - Two kinds of panel, and the last one's fold.** A panel of
  an application's dock is `beside` or `band` (the design above): a
  `beside` panel takes its room in the layout; a `band` panel is hidden,
  or drawn over the work from the edge it names, as tall as what it shows
  and never taller than the work, with a divider on its inner edge, the
  work keeping its rectangle under it; several band panels on one edge
  are tabs of one group. A drag moves a panel only among places of its
  kind. A panel's close mark hides it and reports it to the window's
  owner; closing the last panel of a column closes the column; shown
  again, a panel comes back where it stood. `dock_fold_last` on the dock
  element lets the last open panel of a column fold, the room under the
  bars left empty; by default it does not. Each prop is written in
  `docs/gui-protocol.md` and in both clients' builders. Acceptance: unit
  tests of the measures (the work's rectangle the same with a band shown
  and hidden; a band's height its contents' and capped; the last panel
  folding only with `dock_fold_last`; the column closed with its last
  panel), of the hand (a drag refused across kinds, the band's divider
  moved) and of the report a close mark sends; headless captures with a
  scripted pointer of a band shown and moved, a beside panel folded,
  closed and shown again; the host's own dock still byte for byte as
  `X76` left it.
  *(Done 2026-12-13, with `X76`, whose prop check asked for the dock's own
  prop: a panel's `panel` (`beside`, `band`), the bands measured over the
  work and the work clipped to what they leave (a spectrogram's texture
  included), a band's divider, landings refused across kinds and through
  a band, `dock_fold_last`.)*

- ✅ **X78 - A panel's name, and three verbs over every panel.** Every
  panel of every application carries a stable `name`
  (`spectrogram_settings`, `processes`, `gain_envelope`, `files`,
  `inspector`, `effects`, `arrange`, `sources`, `mixer`, `routing`,
  `groups`, the roll's `events` and `display`, a palette's name) and a
  `title` its bar says. `show_panel`, `hide_panel` and `toggle_panel`,
  each over a panel's name, are one implementation in `clausters_apps`
  that every application composes, rows of the verb table
  (`clausters_editing::verbs`) whose View menu entries and keys
  (`Alt+E`, `Alt+M`, `Alt+R`) name the verb with its panel, and members
  of both clients' editors. They replace the verbs of one panel each,
  every caller moved and each deleted in this change: the audio editor's
  `show_`/`hide_`/`toggle_spectrogram_settings`, `_processes` and
  `_files`, the multitrack's `sources_panel`, `inspector_panel`,
  `effects_panel`, `arrange_panel`, `mixer_panel` and `routing_panel`, the
  roll's `events_panel` and its display panel's. `envelope` and
  `show_envelope` stay: they choose the gain curve's body, and show its
  panel through `show_panel`. `docs/verbs.md`, the manual of
  `clausters-editor`, the client books and the examples that call the
  old verbs move with them. Acceptance: each application's turn tested
  in Rust over each name (shown, hidden, toggled, a name it has not
  refused and the window unchanged); `clients/python/tests/test_verbs.py`
  reading the three surfaces; a search for the old verbs over the tree
  finding none; `npx pyright` and `ruff check .` clean.
  *(Done 2026-12-13: `clausters_apps::panels::{Panels, turn, checked,
  read}`, implemented by the audio, multitrack and notes editors; the verb
  carries its panel after a colon (`toggle_panel:mixer`), a row of the
  table for each View menu entry and the bare three for a script, and the
  host reads an argument-carrying verb as its own entry or its name's
  (`host::actions`); `HostedEditor.panels`, `show_panel`, `hide_panel`,
  `toggle_panel` in both clients, the client reads `panels`, `mixer` and
  `lanes` replacing the per-panel reads. The score's palettes and the
  multitrack's `groups` have no shown state before their dock and take
  their names with it in `X79`.)*

- ✅ **X79 - Every application's panels in its dock.** The audio editor
  (its file list and inspector, Spectrogram settings, Processes, Gain
  envelope), the notes editor (its events and inspector, its display
  settings), the score editor's palettes (with `dock_fold_last` set, so
  they behave as today) and the multitrack (its column as `beside`
  panels, its mixer, routing and groups as a `band` along its bottom
  edge) declare a dock, all in this change; `panels::column`,
  `panels::beside`, `panels::band` and `Side` are deleted, and with them
  every function an application wrote to find its work and wrap it.
  What builds a panel's contents (`parted`) stays, its fold now the
  panel's. An application's window shown as a pane of the host's dock
  shows no bar of its own. `docs/app-behavior.md`'s rule "A panel under
  the work is seen at its whole height" is rewritten for the band, and
  the `gui-apps` skill's `panels` row says what the component is now.
  Acceptance: each application on the headless host, driven by its
  verbs and a scripted pointer: each panel shown, folded, closed and
  shown again where it stood, dragged to another side and into another
  panel's tabs; the multitrack's work the same rectangle with its mixer
  shown and hidden (a number, then a picture); the score's palettes all
  folded leaving the room empty; two windows of one application with
  different panels; an application undocked and in the host's dock;
  `docs/app-behavior.md`, "Checking a change", run for each; both
  clients' examples that show panels run; `clausters-apps` shorter by what
  the applications no longer place, counted in the commit.
  *(Done 2026-12-14: every application declares its dock through
  `panels::{Panel, dock, dock_work}`, and `dock_work` gathers a work of
  several children where they stand (the multitrack's ruler and tracks),
  so no application finds its work or wraps it; `panels::column`,
  `beside`, `band`, `section` and `Side` are deleted, and the mixer's own
  tabs with them (the mixer, the routing and the links are band panels,
  tabs of one band); the score's palettes are panels with `dock_fold_last`
  and `dock_folded`, shown and hidden by name, and open with the first
  alone unfolded, since a column shares its height among its open panels;
  a panel's close mark is reported and recorded (`panels::reported`); a
  window holding a dock is a bare pane of the host's dock. The ground
  under a dock's work was the panel's wash of the group the work is
  gathered in, and the work now stands on the window's ground
  (`Group::work`); a panel hidden beside the work and shown again stands
  after the panels now on its side. Checked by host tests of each
  application by hand (`host/audio_editor/tests/panels.rs`), the dock's,
  headless captures, and the Python examples that show panels (the web
  client's pages are run with the web suite that closes `X80`).
  `clausters-apps` counted against the commit before: the applications'
  own placing code 141 lines shorter, `panels` 153 longer for the
  declaration, the dock and the report, and the score 146 longer for
  palettes shown, hidden and reported by name, which they were not.)*

- ✅ **X80 - The panels' layout kept with the project.** The renaming the
  code editor keeps its arrangement with
  (`clausters_editor::arrangement::rename`, `beside`, `panes`) moves to
  the dock's layout module, where the host and the code editor both read
  it, keeping a group's fold, and the editor's copy is deleted. An
  application's dock is kept by its panels' names (where each stood, its
  group and tab, folded or not, its share) in the `kept` of its window in
  the project's host entry, and laid back over the window as it opens; a
  panel the window no longer has is left out and a new one takes its
  default place. The panels' state kept under a name made of a title
  (`"Processes panel"`) goes. Acceptance: unit tests of the renaming in
  its new place; the code editor's suites unedited; each application
  rearranged, closed and opened again in one project finds its panels as
  it left them, and another project finds its own (headless, through the
  project's entry); the code editor's arrangement restored as before.
  *(Done 2026-12-14: the renaming is `clausters_apps::dock_layout`
  (`rename`, which keeps a group's fold now, `beside`, `panes`), a crate
  below both rather than the host's dock, since the code editor as a page
  links no host; the editor's copy is deleted, and so is the dock's own
  renaming of a window composed again (`Dock::carry` goes through it), a
  second copy found on the way. An application's dock says how its panels
  stand by their names (`Dock::kept`: the splits and groups of those
  shown, the work as `""`, each band's tabs, fold and length) and is laid
  out so (`Dock::lay`, a carry from the dock as it was kept, a panel
  hidden now standing where it was kept to be shown there). The host keeps
  it in the project's host entry under the application (`"panels"`), as
  an application's window is freed and with every write of the entry,
  since a panel's name is the same in every window of its application:
  the next window finds it whatever file it holds, which a window's own
  entry, kept only over a file, would not give. Fixed in the dock on the
  way: tab mates hidden one after the other came back apart. No name made
  of a title was left after `X79`.)*

## Preferences: what each application starts with

*Opened 2026-12-20 by the user.* An application had no choice a reader made
once for every window: the space bar played or stopped everywhere, the audio
editor opened every take as a waveform with its RMS level, and a
spectrogram's settings or a roll's display were remade in each window.

- ✅ **X82 - Preferences for each application.** One window, File >
  Preferences... (`Ctrl+,`, the verb `preferences` of every window's scope),
  its sections listed at the side and the chosen one's page beside them in a
  scroll of its own, each preference a caption, its control and its help
  under, as the forms are; a change is in force at once and each page
  restores its defaults. What may be chosen is **data**
  (`clausters_apps::preferences`: a section of groups of rows, each row its
  key, its words, its kind -- switch, choice, number, text, path, buttons --
  and the value it has until chosen), so a preference is a row and its
  reader. **Each application's own, and only its own shown**: the audio
  editor's (the space bar, follow, the view a file opens in, the RMS level,
  the ruler, every spectrogram setting), the multitrack's (space bar, follow,
  stop at end, exclusive solo, grid, snap, relative grid, the boxes of
  samples' picture, the ruler), the notes editor's (space bar, follow, stop
  at end, grid, snap, the ruler and every display setting) and the score
  editor's (space bar, stop at end, pages or one system); the table of all
  of them is the editing context's (`editing::preferences`), above the
  editors, and the model under every editor. **A preference is what a new
  window starts with**: what a window changes stays its own, what a
  document keeps goes over it, what a script asks as it opens one over both
  (`docs/app-behavior.md`). The space bar's alone is in force at once,
  through the key table as each window goes by it, so a menu, a tip and the
  key sheet say what the press does, and a `play` bound in `[gui.keys]`
  stands. The host keeps them (`host::preferences`) in `preferences.json`
  beside the user configuration, in a page in its storage, read again before
  a window opens, only what was chosen written over what the file holds, a
  damaged file never written over; a headless host keeps none. A panel of
  settings ends with "Use as default" (`settings_default`). The audio editor
  gained View > RMS level (`view_rms`). Clients: `GuiHost.preferences` and
  `set_preferences` (`preferences`, `setPreferences`), over
  `/gui_preferences`, and `AudioEditor.view_rms` (`viewRms`). The code
  editor's own preferences moved to the same window over sections of its
  own, its old dialog deleted.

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

- ✅ **X81 - The applications' engine booted again with another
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

  *Done 2026-12-27.* **Both questions settled the same way: always a boot,
  and one path.** The halves do not split and a running engine takes no field:
  a rate and a width reach every buffer the engine holds, a boot is about
  50 ms on a machine's device, and a second route for a device alone would be
  one more thing that has to leave the applications as they were. The engine
  is replaced inside `AppEngine` (`reopen`), and the server over it stays
  (`OscServer::change_engine`), with its clients, its ring, its defs and its
  buffers; the clock goes on at the same second, and what is counted in
  samples is counted again. The playbacks are cleared before and made again
  after, paused where they were. The configuration is a section of the
  preferences ("Audio", in every application's window; `"engine"` in
  `/gui_preferences` and both clients' `set_preferences`), in force and kept
  once the engine runs so, or refused with the device's reason. A session on
  the engine follows it: the server tells its clients what it runs with now,
  their clocks go on at the new rate, and the ids they hold stay theirs. In a
  page the output is another `AudioContext`. Found on the way: a client over
  the ring registered for the ends of its nodes on a UDP socket at the default
  port, so the node ids of a session on the applications' engine were never
  used again.

## Future directions: the entries that were done

- ✅ **The roll and the score editor as applications of their own** *(the
  user, 2026-10-29, after the eye pass over the multitrack on its
  application)*. The audio editor and the multitrack run on the
  application's thread, with its engine; a roll opened from a box runs
  there too, as a notes member with a transport of its own, but a roll or
  a score opened from a script, and the score a standalone host opens
  (`--score`), still run where they did -- a client's context, the host's
  own owner and its server. Porting both onto the application is what
  would let a box drawn as its page open the score editor again (Found by
  use, "A box drawn as its page opens its roll"). To weigh after `S23`.
  *Done 2026-10-31 in `X25`* ("Where a symbolic score executes"): a roll
  or a score a script opens runs in the host's application
  (`/gui_app_open notes`, `/gui_app_open score`), a roll and a page over one
  sequence are one order there, and `--score` opens `AppKind::Score`; the
  host's own owner and its score editor went.

- ✅ **From the roll to the score** *(the user, 2026-10-05, planning `X5`:
  the conversion to a roll goes one way, and the way back takes decisions
  that can be made later)*. `X5.8` renders a score into an `EventSequence`;
  reading one into a `Sheet` is the other direction, and each part of it is a
  decision: snapping onsets to written values (and to tuplets), spelling
  pitches the events do not spell, finding voices and staves, reading curves
  back as dynamics and hairpins (a hand-drawn curve is no hairpin), and what a
  sequence the roll edited means to the score that rendered it -- whether the
  score is re-read from it, or the edit stays the sequence's. With it, `edit`
  opens a sequence in the score editor (`view`, the presentation a sequence
  has beside the roll), including one built from a client's plain numbers.
  The notation keys (`X5.7`) are what makes the exact case exact: a sequence
  whose events carry them is read back with nothing to decide.

  **Decided 2026-10-06, with the user, and taken with the entry below and
  with `N9` (`crates/clausters-gui/PLAN.md`) as one sequence of work:**

  - **The sequence is the structure, and the page is a reading of it.** The
    reading is a function in Rust, beside the render
    (`clausters_document::events::score`), that decides only what the events
    do not say; it replaces the reduction each client wrote
    (`sheet_from_timeline`, `sheetFromTimeline`). **It never rewrites the
    sequence**: what was played from a keyboard keeps the times and the
    lengths that arrived, and how finely it is snapped is a parameter of the
    reading, changed without touching the data. The meter is given, not
    found, and tuplets are asked for: finding a meter or an irregular value
    in a performance takes an algorithm this does not attempt.
  - **An edit on the page changes in the sequence only what it changed on
    the page.** The page is rendered before the edit and after it, and an
    event the two renders agree on is a note the edit did not touch: its
    event in the sequence stays as it was, with its time, its level and its
    curves. A note the edit touched takes the render's event, notation keys
    and all, so what was decided on the page persists in the sequence. The
    other answer -- the sequence replaced whole by the render -- was weighed
    and left: the first edit on the page would snap every note of a
    performance.
  - **A curve is a note's or a channel's, and that is the criterion both
    ways**, whatever MIDI specification the sequence names: a note's curve is
    a note's mark (a bend straight to the next note a glissando, a level
    moving inside the note a hairpin over it), a channel's is its voice's (the
    dynamics, the hairpins, the pedal), and a curve that is not the shape a
    mark renders as stays a curve of the sequence. In MIDI 1.0 and 2.0 a
    channel says the voice; in MPE a channel is a note's, so the zone is the
    part and its voices are found.
  - A score held as itself is as it was: saved as MEI, and `render_events`
    one way.

  **The steps:** the reading, bound in both clients as the score's
  constructor from a sequence; `edit(sequence, view="score")` with the edit
  written back as above; then `N9`. *(All of it done 2026-10-06; `N9` is
  built, and closed in its own plan with its eye pass on 2026-10-28. What each step left
  open is listed under it.)*

  - ✅ **The reading.** *(Done 2026-10-06.
    `clausters_document::events::transcription::read`, behind the crate's
    `notation` feature and bound as `clausters_core_sheet_read_events`: a
    sequence and a `Transcription` -- the meter, the key, the clef, the beat,
    the smallest value (`division`, a sixteenth), the tuplets admitted, the
    most voices on a staff, whether levels are read -- answered as the sheet
    and which item each event became. An onset is snapped to its beat's grid,
    and a beat is a tuplet's only where one is asked for (or stated by an
    event's `value`) and fits its onsets clearly better, the ends weighing a
    quarter of an onset; a note is cut and tied where such a beat ends, since
    a tuplet fills its beat. A staff is a channel and a voice is found, a
    note that starts under another going to the next; in an MPE zone the
    staff is the zone. A number is spelled by the key -- the signature most
    notes are in where none is given -- on the line of fifths, four under the
    tonic to seven over. A level is read from a curve of steps and straight
    ramps on the dynamics' controller, else from the notes where it changes;
    a line at one level is written with no dynamic. **The exact case**: the
    render's section gained the staves as they are written, `controls` and
    `groups`, and `marks` -- what a note carries that no notation key says --
    so a rendered score reads back the same MEI. `Score.from_events` and
    `sheet_from_events` in both clients are this reading, and the reduction
    each client wrote is deleted; `from_timeline` and `from_notes` are the
    same reading under the names they had, so a chord under a melody is now a
    second voice where it was clamped to one layer, and each note of a chord
    keeps the spelling its own event states. **The emitter changed with
    it**: a run of tuplet values is a group to each written value it fills,
    where it was one group as long as the run, which no barline could cross.
    Core ABI 85.)*
    **Left open by it**, each for when it is met:
    - a level is named by the interpretation's own table, whose amplitudes
      are a synth's: a take's MIDI velocities all fall at its top, so a
      caller reading one hands in a table of its own. It is the entry
      "Dynamics need a model of the instrument and of hearing".
    - a score's repeats are played out in its sequence, so one with repeats
      is read written out, on its first meter alone;
    - a control standing on a rest has no event to name and is not in the
      section;
    - an end that falls in a beat with no onset is snapped to `division`,
      tuplets or not;
    - the keys are the fifteen major signatures, as the model's are.
  - ✅ **`edit(sequence, view="score")`**, the edit written back.
    - ✅ **The write-back.** *(Done 2026-10-06.
      `clausters_document::events::writeback::write_back`: the page rendered
      before the edit and after it, compared item by item. An item both
      render alike leaves its events as the sequence has them; one they
      render differently takes the difference alone -- each key the edit
      changed, written with its family's coherence and the written pitch
      last; a move in time added to where the event was played; its curves
      where they differ. An item only the page after has is new events,
      played by what plays the sequence, and one only the page before had is
      events removed. A curve the two renders write alike stays the
      sequence's own, and one they write differently is the render's, found
      by what it drives and on which channel, whatever it is called. What
      the page says of itself goes into the `notation` section part by part
      where the edit changed it, what has two ends naming the sequence's own
      events; a sequence that had no section gains one only then, and never
      an `items` list, which is what says a sequence was rendered. With it,
      the reading lets an event that states no `staff` take its channel's
      beside others that state theirs.)*
    - ✅ **The editor over a sequence.** *(Done 2026-10-06.
      `ScoreEditor::over` in the crate: the score loaded with the sequence
      read, and from then on an edit of the page written back and recorded
      **as the sequence's** -- its leg is in the events' vocabulary, put back
      by restoring the sequence -- under the sequence's own key, so the page
      and every roll over the sequence are one structure in the order and one
      undo. The score is held while the two agree, so the ids a selection
      names stand across the page's own edits; it is read again when the
      sequence is no longer the one it agreed with -- a step of the history,
      a note moved in a roll, a script's change -- which every verb of the
      editor checks first. `clausters_apps_editing_open_score_over`, core ABI
      86; `edit(sequence, view="score")` in both clients, with the
      transcription's keys as its options, `ScoreEditor.over` the same as a
      constructor, and `view` refused for a presentation a structure does
      not have. What plays there is the sequence itself.)*
      **The page is on the sequence's time** *(found by the user the same
      day, at the first look: the page's line ran twice as fast as the
      rolls')*: an engraver counts a page at 120 quarters a minute where the
      score states no tempo, and what plays over a sequence is the sequence
      on its own map -- a beat a second where it states none. The editor
      takes each time of the page to the beat the page puts it at, and from
      there to where the sequence's map puts that beat.
      **Left open by it**: the standalone host opens no sequence on a page,
      having no door that asks for one.

- ✅ **A sequence as primitive data, by the keys chosen** *(the user,
  2026-10-05, planning `X5`)*. A sequence the score editor or the roll made
  holds everything in its events, and a client wants it back as its own plain
  data -- `[(note, dur), ...]`, or any other set of keys. So the verb chooses
  the keys and yields a list of tuples (or of rows) in that order, in both
  clients, over the events. It waits for `X5.7`, since the keys it chooses
  from are the ones that table settles. Open: what an event without one of the
  chosen keys yields, and whether a chord is one row or several.
  **Done 2026-10-06.** `sequence.to_rows(*keys)` (`toRows(keys)`), over
  `clausters_document::events::rows` through the door the sequence already
  had, so no symbol is new. **A key is read as the event means it** -- a
  `midinote` from a `degree`, a `freq` or `pitches` alone, an `amp` from a
  `velocity`, a `sustain` through `dur` -- `at` and `id` are the event's own,
  and **a key the event does not hold is null**. **A chord is several rows or
  one, by the shape asked for**: a row per event is the sequence as it is
  placed, and `line=True` is one line played back to back, as a pattern
  writes it -- notes that start together one row whose differing keys hold
  lists, `dur` the time to the next row, a silence a row of its own.
  `EventSequence.from_rows` reads either back, which is what makes a list of
  plain numbers a sequence. **With it, by the user the same day**: the voices
  of a score are sequences of their own -- `sequence.separate(by)`, by voice,
  staff or channel, each part with its curves and what the whole says of its
  page -- and the MIDI specification follows one rule
  (`EventSequence::midi_fit`): MIDI 1.0 where no note carries a curve of its
  own, MPE where one does and the sequence is one line, MIDI 2.0 where it is
  several. The render names its sequence by that rule, so a one-voice score
  with a glissando is MPE now, where it was 2.0.

- ✅ **The applications' window chrome in standalone** *(recorded 2026-09-24,
  the user: "to be able to run the host's applications standalone, the window
  will need to have chrome, and that is not implemented yet")*. A standalone
  host runs the applications with no client beside it, so whatever a script
  would set — a switch, a mode, a setting — has to be reachable from the window
  itself, and today the windows have no chrome for it. The audio editor's loop
  is a key and a status line precisely because there is none (X8). What the
  chrome is, and which of it is the application's rather than the widget's, is
  the design. *(2026-10-04: the elements it is composed from exist in the host
  — a window's menu bar, a context menu, tools, tips, tabs, sections and a
  dialog (`G37`–`G40`, `crates/clausters-gui/PLAN.md`; the `panels/chrome` example holds
  one of each). Which entries an application puts in them is still this
  entry's.)* *(2026-10-06, the user, with the score editor the one application
  that has chrome: an application run standalone has its chrome, since that is
  how it is handled there; run from a client it is optional -- the entry below
  -- so what this entry designs for each remaining application is the
  standalone window, and a client opening it bare is part of the acceptance.)*

  **Done 2026-10-06** for the audio, multitrack and notes editors, with the
  score editor as the model and the field's menu conventions (the user asked
  for both): **File** (Save where the window writes its work, Close), **Edit**
  (Undo, Redo; Cut, Copy, Paste -- and Paste mixed in the audio editor --,
  Delete; Select all; Split, Join, Quantize in the multitrack and the roll),
  **View** (Zoom to fit; the multitrack's Reset track heights and Compact
  tracks), **Transport** (Play or stop; the multitrack's Pause and Stop; Go to
  start, Go to end; Loop), **Track** in the multitrack (Add track) and **Help**
  (Keyboard shortcuts). A toolbar under it holds the transport -- the host's
  verbs as tools, or the multitrack's own row by name with its clock -- and
  the edit tools. Composed once in `crate::chrome` and dressed onto each
  window with its `main` view; the vocabulary is the one decided in
  `crates/clausters-gui/PLAN.md` ("The whole interaction vocabulary is provisional").
  **Bare from a client**: `"chrome": false` in each open request, passed by
  both clients from the editor's `chrome`; the multitrack's transport row then
  stays under it as before. A pick reported as `"menu" <verb>` is read as the
  verb (`Converse::reads_menu_as_verbs`; the score editor keeps reading its
  own). The standalone host numbers the tools of its own windows, which a
  client does on the way out.

- ✅ **An application opens without its chrome from a client** *(asked for by
  the user 2026-10-06, over the score editor, as a rule for every editor once
  it has chrome: it must be possible to run one from a client with no chrome,
  the client editing through the handle; the application is lighter that way;
  the keys are kept; and what matters most in editing a roll or a score from
  a client is reading back the notes or the events a hand edited, to add to
  or process in code)*. **Done 2026-10-06 for the score editor**, where the
  chrome is: `"chrome": false` in the open request (`ScoreEditor::set_bare`)
  opens the page in its scroll and nothing else. The switch is in the crate,
  where the window is composed, so a client passes one option through: a bare
  editor names no tool, palette entry or dialog for the caller to number, and
  composes no menu bar, no status line and no symbol table. **Absent rather
  than hidden** -- the user's condition for hiding was that it cost nothing,
  and what is not composed is not engraved for, sent or corrected: the
  example's window is 3 widgets where the whole one is 233, a def of 26 kB
  where it is 113 kB, and a turn that moved the input state corrects the
  window's `keys` alone rather than every tool and the whole menu bar. The
  keys stay because they were never the menu's: the window's `keys` prop
  names scopes of the host's table. Both clients: `chrome` on `Editor` and on
  `edit` (`chrome=False`, `chrome: false`), on the base class so the option
  is every editor's and an editor with no chrome opens the same either way;
  the default is the whole window. Reading back was already there and is now
  the example's step (`alone()`, the page's *page alone*): the score the
  client holds is the edited one (`sheet`, `render_events`), and `on_change`
  is told once per gesture. What it left is the entry below.

- ✅ **A bare window does not say why a verb was refused** *(left by the
  entry above, 2026-10-06)*. The reason a refused verb has is shown on the
  status line, and a bare window had none: the verb answered `false` and the
  reason reached nothing. A gesture's refusal reached the host's own status
  bar, through the acknowledgement of its stamp; a verb a client calls has no
  stamp, so its answer settled nothing and the host dropped the reason.
  **Decided 2026-10-06, by the user**: the bare window keeps the status line
  the whole window has.
  **Fixed 2026-10-06**: a bare editor composes the status line under the page
  (the page, its scroll and the line), and a verb refused through the handle
  corrects the line with its reason -- in the whole window as well, where the
  same reason was dropped the same way. Pinned in the crate and in both
  clients' tests.

- ✅ **A window shows its keys with F1** *(asked for by the user 2026-10-06:
  a window with no chrome shows its shortcuts with F1, in a modal window that
  scrolls, to look them up quickly; the modal closes with its own close mark
  or Escape)*. **Done 2026-10-06, in the host**, where the key table is: `keys`
  is a host verb bound to F1, and it opens a sheet in the popup layer, in the
  middle of the window, under a title strip that ends in its close mark. It
  lists every key in force in the window -- a section per scope the window
  names, the one read first at the top, then the table's own rows -- with a
  chord a scope takes over listed only where it holds; the table's own verbs
  read in words and any other verb as its name. Nothing on it is picked: a
  press anywhere but the close mark is swallowed, the arrows, Home and End
  scroll it, and the close mark and Escape take it down. Every window has it,
  since the table is every window's; a bare one has no menu to show a chord
  beside an entry, which is why it was asked for there.

- ✅ **The multitrack's stop-at-end in standalone: a key, saved in the
  session** *(decided by the user 2026-09-24; out of X8; done 2026-10-07)*. The switch exists
  (`MultitrackPlayback::set_end`, bound in both clients as `Playback.end`); the
  standalone host needs a key that flips it and the session to keep it, so a
  reopened session stops where it stopped before. *(The chrome it waited for
  landed 2026-10-06: the switch can be a Transport entry and a tool beside
  Loop.)*
  *(Done, with two things the user fixed on the way, 2026-10-07. **Where it is
  kept**: a field of the session, `end`, in the three forms a playback's end
  already has -- absent for a pass that rolls on, `"contents"`, a number of
  seconds for an end marker. Not in a view, since it changes what is heard,
  and not in the multitrack, since it is no edit. The type is the document's
  now (`clausters_document::End`), and both clients' `Session` carry the
  field. **An end marker is carried by the contents**: a region placed past
  one takes the marker with it (`End::carried`, applied by the playback at
  each sync), while a marker put inside the contents is an early stop and
  stays. **An end bounds no view**: it is where a pass stops and nothing
  else, sent to the server's transport and read by no window, so the time
  axis scrolls and zooms out past it.
  The switch is the window's verb `stop_at_end`: `Shift+L`, declared by the
  window in a scope of its own of the key table, *Stop at end* in the
  Transport menu and a tool beside Loop. It flips the end between open and
  the contents; the editor keeps no copy, and whoever holds the playback
  flips it there. The standalone host reads the end with the session, tells
  the playback when it makes one, says the switch on the status line and
  writes it on a save, with no server needed; both clients flip their
  playback's `end`, and a script copies it into `Session.end` when it
  saves.)*

- ✅ **Effects in preview in the audio editor** *(out of X7; removed
  2026-10-23 with the gain envelope's preview, the turn to disk's eighth
  decision)*: the first
  insert is the take's gain envelope, heard through `ReplaceOut` and a
  linear-ASR `LinXFade2` bypass, then paused at exact dry. Preview on/off,
  remove and Apply are distinct verbs. The processed picture uses a scratch
  buffer through the existing signal's `preview_buffer` prop.

  **Resume and order.** Resume preserves effect state; transport-addressed
  automation reads the current position immediately, including after a locate
  or loop wrap. A future stateful insert retains its frozen tail as well;
  removing and enabling it creates fresh state. Chain order is the stored
  insertion order of the read/replace nodes. A reorder rebuilds the affected
  suffix in its requested order, with the same port values and fresh DSP
  state, rather than issuing a forbidden manual move in an auto group.
  The first chain has one gain insert and no reorder control.

  **Ownership.** The playback owns the dry bus and gain synth id. Readers
  and pass use that bus through their ordinary ports; auto order supplies
  their dependency order. A synth paused by its ASR can then be resumed by
  its own id, unlike a private member hidden under a slot group. The gain
  table and scratch picture are made with the same buffer gain operations
  as Apply and freed with their insert. Preview switches are outside undo;
  applying and the curve edits retain the existing take history.

- ✅ **Several files in one audio editor** *(out of X7; closed 2026-10-17)*.
  The Rust application holds the open files; a hideable `table` left of the
  editing view lists them (View -> Files). `open_file` takes a path or a list;
  the Open form is the host's `files` chooser with Ctrl/Shift selection; New
  file adds to the editor. Each file keeps its parts, gain curve, cursor,
  selection, layers and its own undo order (`docs/decisions.md`, "The files
  an audio editor adds walk orders of their own"). A switch stops the one
  server transport and locates it to the file's cursor.

- ✅ **A roll with no sequence: whether the bare `pianoroll` stays** *(the
  user, 2026-10-01, deleting the bare `multitrack` builder in
  `clients/python/PLAN.md`, `C57.0`; one question of `X6`; decided and done
  2026-10-07)*. Both clients
  still build a `pianoroll` widget by hand, over no `EventSequence`: in
  `editors/pianoroll` and `editors/pianoroll_midi`, and in a column of
  `panels/gestures`. The two editor examples predate the notes editor (`X3`)
  and teach what it no longer is — their docstring had the OSC markers
  edited by hand, which they no longer are (`C57.0` names them `OscMarker`) — and `edit_notes` and
  `edit_midi_file` show the same through the application. Open: whether a
  roll drawn with no sequence has any use (a multitrack's had none: an edit
  has nowhere to live), and so whether the builder and those two examples go,
  as the bare `multitrack` did, or stay as a view.
  *(Decided by the user 2026-10-07: it goes -- "it is old code that is no longer used that way". Removed from both clients in one commit: the `pianoroll` builder
  and its model name `notes`, the curve-point helper only it called, the two
  editor examples and their pages, and the roll column of `panels/gestures`,
  which now shows the table over a ruler and a waveform. The host's `notes`
  element stays, as the notes editor's; a `Source` still carries `notes` and
  `osc` through the generic `node`. What that left open is the entry below.)*

- ✅ **A roll that paints what is played has no door and no example** *(left
  2026-10-07 by the entry above; done the same day)*. The host's roll takes `midi_in`: it opens
  a MIDI port and paints incoming notes into the roll, reported as ordinary
  `"notes"` events. The bare builder was its only named door and
  `editors/pianoroll_midi` its only example, and both are gone; the notes
  editor's window states no `midi_in`. Reaching it now takes the generic
  `node("notes", midi_in=True)`, over no sequence. It belongs with the
  editor's recording (`X3.10`, through `PLAN.md` `T10`): whether a roll that
  records shows the notes as they arrive through this prop, or only the take
  the server wrote.
  *(Done: the door is the notes editor's. `midi_in` is an option of the
  editor -- `edit(sequence, midi_in=True)`, `midiIn` in the web client -- which
  the crate's editor states on its roll and in every correction of it. What the
  host paints comes back as the `"notes"` a hand's edit reports, so a played
  note is an edit of the sequence: in the history, undone with the rest, and
  drawn in every other window over it -- which the bare roll, over no sequence,
  could not say. `editors/edit_notes` opens its first roll that way, in both
  clients. Painting from a script needs no door at all now: a `MidiFunc` that
  adds events to the sequence redraws the roll, which is what the removed
  example did by hand with `/gui_set`. The recording question stays where it
  was, with `X3.10`: this is the host's live input, at the play line, and a
  take the server records is another thing. The host in a page opens no MIDI
  input, so there the option is carried and nothing is painted:
  `crates/clausters-gui/PLAN.md`, Found by use, "The host in a page opens no MIDI
  input".)*

- ✅ **The roll as an editor of everything a sequence holds** *(designed
  with the user, 2026-11-10, after studying three rolls: one that writes
  articulations and a continuous pitch over its notes, and two conventional
  MIDI editors)*. What the roll lacks is not new structures but the editing
  and the seeing of the ones a sequence already has: its notes, their
  written data, the curves of its channels and those of each note. The
  principles first, then the work, in two groups. It carries items 1 and 10
  of "The roll's two modes are not yet an editor a hand can trust", in Found
  by use. *Folded into `X37`-`X42` on 2026-11-10, which keep these
  principles; what stays open here is the drawing of slurs, which `X42`
  waits on.* *(The drawing of slurs is taken by `X43`, and done with it
  2026-11-10: nothing of this entry is open.)*

  The principles:
  1. **Verbs first.** Every action below is a verb of the one table,
     defined for each of the roll's cases: MIDI or notation, monophonic or
     polyphonic. Its keys and modifiers are the key table's, which a user
     changes, and their defaults are chosen last.
  2. **One format at a time.** MIDI 1.0, MPE, MIDI 2.0 and the written page
     each decide which keys are shown and edited and which curves exist at
     which level. Going from one to another is a conversion, already an
     undoable edit; the roll never edits two formats at once.
  3. **Colour is the voices', the staves' and the parts'**, never a note's
     parameter.
  4. **Every curve but one is an automation**: a channel's in a lane under
     the plane, a note's drawn against its box, as the bend already is.
     Showing another is choosing which parameter is shown. The two new
     pictures are the continuous pitch line and the page's glyphs in
     notation mode.
  5. **What is general is the library's.** Respelling, scales and harmony
     are the core's, used by the roll, by `crates/clausters-notate` and by
     both clients alike; quantization is `crates/clausters-notate/PLAN.md`'s;
     the roll calls them.
  6. **Choosing what is shown is a panel, never a dialog.** Which curve a
     lane shows, which note parameter is drawn, the event list and the
     inspector are sections of `crate::panels` beside the plane, shown or
     hidden, as the audio editor's spectrogram settings are. A modal dialog
     asks before an act (unsaved work, a conversion's options) or reports
     work in progress, and nothing else.
  7. **No new widget, and no floating bar.** The roll composes what exists:
     the menus (as the score editor's page options and the audio editor's
     spectrogram settings are reached), `panels`, the `table`, a `choice`
     in its `tabs` view over a `stack`, the `curve`. What a roll's engine
     does that is its own (a phrase's variations, a rendered waveform) is
     not the roll's; reading MIDI and MEI or MusicXML files exists already.

  Basic editing:
  - **The verbs per case**: create, move, resize, select, delete, split,
    join and transpose, in one table in `docs/app-behavior.md` with a test
    per rule.
  - **A split is the document's.** Today the host cuts the drawn note and
    the second half comes back as a new note holding only what the roll
    draws: its curves, its marks and its written value are lost. As a
    region is split in the multitrack, an event split at a time becomes
    two, the second a new event carrying the first's keys, each of its
    curves cut at the point, and in notation mode the written values of
    both halves read again.
  - **Selection by data**: by pitch, channel, voice or staff, as filters of
    the editing crate that both clients call; a drag that erases what it
    crosses; the whole selection resized by one note's edge.
  - **Transposition** by a semitone and by an octave; in notation mode by a
    step of the key, respelled by the core.
  - **Velocity in a lane of bars** again, one bar per note at its start: a
    bar or the selection dragged, and a drag across the lane setting a
    ramp. It shows only the voice or the channel chosen, when one is. This
    reverses the decision of 2026-09-27 that moved velocity into the note
    (`docs/decisions.md`), which is corrected with it.
  - **The page's marks on a note**: staccato, tenuto, accent, marcato and
    the breath, which takes length from a note before the next attack; and
    the dynamics. Not a trill, which a page writes as notes, nor a fermata,
    which belongs to the tempo map.
  - **Curves by format**: a channel's or a note's curve added or cleared
    among the targets the format allows. Under MIDI 1.0 a channel's
    controllers, bend and pressure, and a note's poly pressure; under MPE
    the master channel's controllers and each note's bend, pressure and
    CC74; under MIDI 2.0 each note's own controllers and pitch as well.
  - **Tools that change the pointer** (draw, erase, stretch): the host
    cannot set the pointer's shape. An element would say which pointer the
    point under it means and each front would set it; the multitrack's
    grips stand where that capability was missing.

  Visualization:
  - **Colour by voice, staff or part.**
  - **What is under the pointer**: the name, the MIDI number, the velocity
    and the channel, and in notation mode the written value, the spelling,
    the dynamic and the marks. On the status band now, as a reading of the
    host's beside its history (as `progress` is beside it), and as a hover
    tooltip once the host has one.
  - **The continuous pitch line**: the pitch that sounds over time (the
    note's, its own bend and, under MIDI 1.0, the channel's bend over the
    note that sounds), drawn over the boxes, joining the boxes of a line
    where they are joined and cut where they are not. It replaces the
    straight links joins are drawn with today. A function of the library
    computes it, so the score editor can read it too. A channel's bend
    stays a lane, and the two can be seen at once.
  - **The page's glyphs in notation mode**, from the SMuFL outlines the page
    already sends: the marks over a box, the breath at its end, a dynamic as
    its glyph. No ties: a box is continuous across a barline, where a
    page's notehead is not. Slurs are open: a monophonic legato is already
    the pitch line and a piano's is the overlap of its notes, so a drawing
    is shown to the user before anything is decided.
  - **Lanes that read.** The keyboard's column is too narrow for a label,
    so the lanes' labels are the tabs of a tab view (a `choice` in its
    `tabs` view bound to a `stack`) over the curves that stand apart from
    the notes, a channel's and the spanners, one shown at a time with its
    value ruler. The fixed `CURVE_H` gives way to the height a lane needs.
  - **The event list and the inspector**, as panels. The events as text in
    a `table` (the time in bar:beat, the kind, the pitch, the length, the
    velocity, the channel, and the written keys in notation mode; a curve
    as a tree of its points); the selection's data, a value that differs
    between the selected notes shown as such. Both follow the roll's
    selection both ways, and an edit there is an intent of the document,
    with its history.

- ✅ **Quantize on a page** *(raised by the user, 2026-11-01, reading the score
  editor's key sheet)*. A page has no grid, so its window offers no quantize; a
  page's written values could still be quantized as a verb of its own, which is
  a design of its own rather than the grid's.
  *Settled 2026-11-09 by the user*: the score editor gets no quantize of its
  own. A played rhythm becomes written values by the roll's quantize to its
  grid, or by the quantization step of `crates/clausters-notate/PLAN.md`
  (`Q5`), which is where reading a performance as a page is designed.

- ✅ **Whether the multitrack keeps its score boxes** *(left to the user
  2026-11-09, when engraving a box by parts was measured and not taken:
  `crates/clausters-gui/PLAN.md`, Found by use, "What a score box of the multitrack
  left open")*. A box of notes drawn as its page is engraved whole after
  every edit of its sequence (about 190 ms at a thousand notes and 2.3 s at
  five thousand, on the application's thread), and the project follows the
  engraver rather than replacing part of its layout.
  *Settled 2026-11-09 by the user, for now*: the multitrack does not keep
  its score boxes; a box of notes is drawn as a roll, and the page is the
  score editor's. This is where the project stands, not a rule against
  them: the question may be opened again, and the measurements above are
  what it would start from. The removal is "The multitrack's score boxes
  come out" in Found by use.

- ✅ **What a sequence is, as a thing that is edited, and what a change of
  representation keeps** *(the user, 2026-11-10, reading the open question
  of "A performance's joins are lost when the roll writes it as
  notation")*. The user changed their mind on principle 2 of "The roll as
  an editor of everything a sequence holds" ("one format at a time, and
  going from one to another is a conversion"): **going between
  representations and editing modes must not lose the keys of the other
  formats**. Today a conversion renders the page afresh, and what the
  performance held that the page does not write (the joins first, but any
  key outside the target's set) is gone. The user's point is that this is
  not clear conceptually, and the reason is that the **file as an editable
  object** was never defined: a MIDI 1.0 file, a MIDI 2.0 file, an MPE file,
  an MEI or MusicXML score each hold a different set of data, and the roll
  treats a sequence as though it were all of them at once. Two ways out,
  both open, to be decided before any fix of the joins:
  1. **Define the compatibility of the data sets**: which keys each format
     holds, which a conversion carries over to the same notes, which it
     keeps aside untouched for the way back, and which it cannot carry;
     a switch that would lose something says so, or is not offered.
  2. **Make the format the file's**: a sequence is opened *as* one of those
     files, a change of format is an explicit conversion of the file into
     another (a new document, or a Save as), and the roll offers only the
     editing mode the file's format supports.
  Whichever is taken, the joins' question below is answered by it, and
  the roll's modes, the conversion dialog and `docs/app-behavior.md` ("The
  roll's verbs, case by case") are read again against it.
  *Decided 2026-11-10 by the user: the second way* (`docs/decisions.md`, "A
  file says which application it belongs to, and the format is the
  file's"). What is open is its design, to be taken into a milestone: the
  file as the roll's object (what it holds per format, how it is opened,
  saved and saved as), the editing mode each format allows, the conversion
  as a file into another (and what it carries to the same notes), the
  roll's File menu, and the clients' surface for all of it. *Taken into
  `X44` the same day, and done with it 2026-11-11.*

- ✅ **The applications as modules that read apart** *(a refactoring to
  evaluate, asked by the user 2026-11-12, once the workspace's review is
  in; done 2026-11-12)*. The crate is 53 thousand lines and already has a module per
  application (`audio`, `multitrack`, `notes`, `points`, `score`) beside
  what they share (`application`, `editing`, `chrome`, `forms`, `panels`,
  `closing`, `file`, `ruler`, `samples`, `turn`). A crate per application is
  not the direction: the applications are composed of components written
  once, and what they share is the larger half. What is to evaluate is
  whether the modules are as separate as their names say: which application
  reaches into another's module, what a shared module knows of one
  application, and whether the shared half has an order of its own. To be
  measured by reference first, as the host's layers were (`crates/clausters-server/PLAN.md`,
  `R19`), and only then decided.

  *Measured.* Tests apart, the modules already had an order, with four
  kinds of reference against it. The audio editor and the multitrack named
  the editing context that opens them, for three things that were never the
  context's: what an editor hands the engine the context holds
  (`editing::held`'s take and its lists), a sound file's header, and
  whether two paths name one file. The notes editor reads its marks'
  symbols from the score's palettes. No application reaches into another
  except to place its view (the multitrack's boxes are the audio editor's
  take and the notes editor's roll, the audio editor's envelope is the
  points editor's), which is the rule and points one way. `closing` and
  `turn` name each other and are one layer.

  *Decided.* The order is written as six layers in `docs/architecture.md`
  ("The applications' modules and their layers") and held by
  `crates/clausters-checks/tests/apps_layers.rs`, which shares the host
  check's reader (`clausters_checks::modules`). The three things moved down:
  the take and its lists and the header to a module of their own, `takes`,
  and `same_file` to `file`; `editing::held` keeps the engine's trait. The
  notes editor's reference to the score's palettes is the test's one
  exception, entered below under Found by use.

- ✅ **What holds a transport: a window, a document or what sounds**
  *(the user, 2026-12-01, on one engine serving every application of a
  host)*. A host's applications play on one engine of 64 transports, the
  limit of the shared segment's table (`MAX_TRANSPORTS`), half of them the
  applications'. A window holds one from its opening (an audio editor, a
  roll, a score page) and every multitrack shares transport 0 (both in
  Found by use). Three shapes were weighed: **one instance per
  application**, New and Open adding a document to it as the audio
  editor's file list already does, at the price of two documents of one
  application sounding apart or side by side; **a transport lent to what
  plays**, taken on play and given back on stop, linked views sharing
  their unit's; and **a transport taken on a window's first play** and
  kept until it closes, as the host's take monitor takes its own. The
  lent transport was proposed, and read against the server (2026-12-01)
  it does not fit as stated:
  - The stop is the binding. `/transport_stop` freezes the governed group
    and unbinding thaws it, so a stopped session that gave its transport
    back would run its tracks. Giving it back needs a group frozen with no
    transport, a change to the server.
  - A multitrack's master (its strip, meter and declick) follows the
    transport and runs while it is stopped; unbound, its nodes read
    transport 0, the script's.
  - A lane of notes names its transport when it is made
    (`AppEngine::lane_new`), so a lease remakes it.
  - A stopped transport stands on the cursor with its readers filled there
    (`cue`), which is why a play starts at once; a transport taken on play
    pays a locate and a first fill.
  - A transport governs one group and is followed by one, so views sharing
    a lease nest their groups under the unit's instead of binding each.

  What a session costs at rest: its master runs every block, its tracks
  are frozen, and each track keeps a reading thread (parked, waking every
  100 ms), a fed ring per channel and up to eight open files. Taking the
  transport on the first play needs no server change and moves only where
  it is allocated, and leaves the limit at about 31 windows that have
  played. The choice is open.
  **Decided 2026-12-01 by the user: the window holds its transport, from
  its opening until it closes**, the multitrack's included. Taking it on
  the first play was weighed after this reading and set aside too: it
  defers each playback's whole structure to that play, needs a play cursor
  with no clock before it, and grows every playback a state of its own,
  for a limit nobody reaches. The server allocates transports at boot and
  knows nothing of windows, and stays so. The multitrack's part is the
  Found by use entry "Every multitrack and the script play on transport
  0"; the decision is `docs/decisions/apps.md`, "A multitrack's window
  takes a transport of its own".

- ✅ **A client reads what an application holds, the same way in every
  application** *(done 2026-12-01, the six entries below each ticked with
  its record; the user, 2026-12-01, asking how a structure goes from a
  client to an application and back: a client opens a score editor, the hand
  writes a melody, and the client reads its pitches and durations into a
  pattern)*. The way back already works for a structure the client handed
  over: the window opens over the client's object (a `Multitrack`, an
  `EventSequence`, a symbolic `Score`), that object reads and writes the
  application's while the window is open (`_RemoteHandle`,
  `_RemoteSequence`), and the window hands it back with what it left when it
  goes. Six things are missing, one entry each below.

  **What holds for all three, and is each one's acceptance: the client API
  behaves the same in every application** (the audio editor, the
  multitrack, the roll, the score editor, the points editor): the same
  members under the same names, a change seen at the same moment, the same
  handle whoever opened the window, and the same in both clients. An
  application that does it its own way is the defect, as the change notice
  only the multitrack sends is today. The points editor runs in the client's
  process rather than the host's, and answers the same members all the same.

  - ✅ **A document the client did not hand over is read.** *(Done
    2026-12-01: `read()` reads whatever the window holds, `None` where it
    holds no document; a let-go hands the structure back and leaves the
    handle holding the window, told its changes and its close, while the
    window asks before a close loses work, and only a window no client
    holds is taken over by another's open of its file.)* A window opened
    over nothing (`open_app(app=...)`), or one whose document was replaced
    (`new_file`, `open_file`, from its File menu or from the handle), was
    the host's own: the handle let go of it, and a structure the hand made
    there, a melody written on an empty page, could not reach the client.
    The handle reads the document its window holds now, whichever it is, as
    the same kind of object it hands back for one the client gave.
  - ✅ **An application open on a host is found, and taken by its id.**
    *(Done 2026-12-01: `/gui_app_list` and `/gui_app_open`'s `{"window":
    id}`; both clients' `app_windows`/`appWindows` and `open_app(window=)`
    / `openApp(null, { window })`, answering the application's editor over
    no structure of the client's, which reads with `read()`; a window
    another client holds is refused.)* Nothing listed the applications'
    windows a host holds, and nothing handed a client a handle over one it
    did not open: one the user opened from the
    dock's buttons or a File menu, or one another client opened. The handle's
    `adopt` brings its own window in step and is not this. A listing (the id,
    the application, the title, the document) and a handle taken from it,
    the same handle `open_app` answers.
  - ✅ **A change made in an application is told, from every application.**
    *(Done 2026-12-01. What was wrong was narrower than this entry said:
    the host already told every window a client holds, whatever its
    application, and only the protocol's reference named the multitrack
    alone. The defect was an edit that renders: its context moves when the
    render lands, a later tick than the gesture, and nobody looked then, so
    a hand's reverse or gain in an audio editor was never told. The
    application thread now keeps the version its clients know, tells what a
    hand moved, a render included as it lands, and takes as known what a
    client's call moved.)* `/gui_app_changed` was read as sent by a
    multitrack window alone, for a hand's change, to the client that opened
    it. A client reading through the window reads what
    is there now, and cannot react to an edit when it is made. Every
    application tells, with the same message and its editing context's
    version, and a client that took a window by its id is told as its opener
    is. Whether the notice carries what changed (the edit log,
    `crates/clausters-document/PLAN.md`, "The host keeps the pile and a
    client reads what changed") or only the version is decided with that
    entry.
  - ✅ **A read is whole, and carries its version.** *(Done 2026-12-01:
    `Editing::read`, the door's `{"read": {}}` and query `version`; both
    clients' `read()` and `version` on every application's handler, the
    points editor's included.)* Through the window a client read one call
    at a time, so a hand's edit between two calls gave a read that was half
    before it and half after. A read of the whole structure at once,
    answered with the editing context's version, which is the version a
    change notice names, so a client can tell whether what it holds is
    still current.
  - ✅ **An audio editor's samples cross by disk.** *(Decided by the user
    the same day: the samples are written to and read from disk, never
    streamed, for the amount of samples an audio editor holds. Done
    2026-12-01 with the read above: the audio member's `write` action,
    `Command::Write`, which consolidates the take into a file the take does
    not read and commits nothing; with no path the host writes it in a
    working folder of its own for reads, which lasts as long as the host.)* What
    comes back from an audio editor today is the take's description
    (`parts`, spans of files) and a `SoundFile` once it is saved; the
    samples edited, unsaved, do not reach a buffer of the client's server,
    and the application's engine is not that server. The application writes
    what its take holds now to a file, a write that is not a save (the
    document keeps its file, its dirty mark and its history), and the
    client reads that file into a buffer as it reads any other
    (`/buffer_allocRead`); the other way, a client hands a file, never its
    samples. In a page the disk is the origin's private file system, as
    every path there is.
  - ✅ **How long a document made by hand lives.** *(Done 2026-12-01:
    decided in docs/decisions/apps.md, "An application's window outlives its client, which holds it until it lets go (2026-12-01)": `/gui_app_release`
    and the handlers' `release()`; a code editor session that ends lets go
    of its applications' windows and frees the rest; a window the code
    editor's menu opens is the host's own.)* Nothing said what became of a
    window's document when the client that opened it closed its handle, let
    go of it or left, nor whether a host a client launched ends with that
    client. Taking a window by its id needs the document to
    still be there: what outlives the client, and what a client's leaving
    does to a window it opened, are decided here, the same for every
    application.

- ✅ **Persist an application's multi-file workspace** *(ownership audit,
  2026-10-18)*. Saving an audio file is not saving the open-file set. Define
  whether file order, focused file and presentation settings belong in a
  workspace format, how references are resolved across disk/OPFS, and what
  reopening a missing or changed file means. Do not serialize live resource
  leases, clipboard contents or pending operations into a GuiDef. The current
  application-state track keeps this state transient.
  **Widened by the user, 2026-12-06:** the code editor and each application
  keep the state of their windows as applications of their kind do by
  custom, and above all when a project is opened, which brings back what
  was open in it as it was. Today the code editor keeps its own in
  `settings.json` (its open files, the dock, the window), one set for every
  project, and the applications keep none. What is decided first, per
  application and from the field's conventions (read in the manuals, not
  invented): what belongs to the **document** and is written in its file
  (a multitrack's zoom and scroll, a score's view), what to the
  **project** (the windows open, their documents, the dock's pages), and
  what to the **application** across projects (its panels shown, its
  sizes); and what a project opened on another machine, or in a page,
  makes of what it finds.
  **Decided with the user, 2026-12-06.** The behavior is the one code
  editors have for a folder they open, extended to the audio
  applications: the project is found as it was left the last time, with
  no command to save it, since a project is a folder and each document is
  saved by its own Save (`clausters-project.json` stays a marker that
  holds nothing). The four layers are the ones above, and the manuals of
  the field agree on where each goes: the view a document is edited in
  (a multitrack's zoom, scroll and track heights; a score's view) is
  written in the document when it is saved, as a project's last view is
  saved with it; what windows are open over the project, with which
  documents, and the dock's pages and panels, is the project's, kept by
  the machine (the user's data, by the project's folder) as the folder's
  workspace is in a code editor, written as it changes and read when the
  project is opened, so nothing in the folder changes when only a window
  moved (`docs/app-behavior.md`: what is the user's is written in no
  project); and an application's own panels and sizes are its settings,
  for every project. A project opened where no state of it was kept (on
  another machine, in a page whose storage never held it) opens with the
  machine's last layout and no window but the documents' own views, which
  travel in their files, as the field applies the local last view to a
  project made elsewhere; a document the kept state names that is gone or
  moved is left out and said, never a window over nothing.
  **Kept state is declared, never enumerated** (the user, 2026-12-06: the
  applications keep growing elements whose state has to be kept). No store
  names a field: each element declares what of it is kept, each window
  which of its widgets keep theirs and with which layer, and each layer's
  store holds opaque JSON by stable names, read tolerantly, so an element
  added later is kept with nothing written anywhere else. The means are
  the host's, archived in `docs/history/plans/gui.md`, "G67-G69: Kept
  state, what a window is left as"; the applications' part is `X57`.
  *(Done 2026-12-06 as `X57`, with the host's G67-G69: the layers are
  kept as decided above.)*

- ✅ **The real-time stretch sounds far below the offline one** *(the
  user, 2026-12-10, by ear on the stretch example)*. The grains of the
  real-time tier (`clausters_core::dsp::stretch::grains`) roughen a
  mixture or a glide, since one slide per grain cannot put every partial
  in phase; their chain restarts every block for locating, a join that may
  not meet; and a transposition reads them linearly, with no anti-alias.
  The reader reads ahead of the playhead, so a vocoder fits the real-time
  tier too, its phases reset where a reader locates.
  **Measured 2026-12-10**, through the take reader, against outputs
  synthesized at the target length and pitch (a chord of harmonic tones, a
  glide, noise bursts, a vowel with vibrato under three formants), by the
  mean log-spectral distance over 85 ms windows (dB, lower is closer):
  - a chord stretched 0.5 to 3 times: grains 1.6-2.7, vocoder 1.0-1.3; a
    glide: 0.32-0.48 against 0.09-0.14; a vowel: 4.7-7.1 against 2.6-6.3;
  - transposed -12 to +12 semitones, a glide: grains 0.26-0.80, getting
    worse upward, vocoder 0.08-0.18; a vowel upward 5.3-8.2 against
    2.5-2.9, but **downward the vocoder is worse** (4.0-4.1 against
    3.1-3.6): a transposition down compresses first, and the vocoder's
    compression is its weak side (a vowel at 0.5 times: 5.1);
  - noise bursts: the grains double every burst once the factor leaves
    1 (the spectral error is above the burst's own energy at any factor
    from 0.75); the vocoder smears them less near 1 and as much at 3.
  The grains lose everywhere but downward transposition. The measure also
  found the vocoder's kept formants wrong (the lowest partial up to 15 dB
  loud), fixed on the day. Still to decide: whether the real-time tier
  becomes the vocoder, and the vocoder's compression (an analysis hop no
  wider than a quarter of the window when it shortens).
  **Done 2026-12-10, as the user chose after the measure**: the phase
  vocoder is the real-time tier's algorithm and WSOLA stays as a simpler
  one, chosen for the whole multitrack (`Defaults::real_time_stretch`, the
  Region menu's Stretch while playing, `Multitrack.real_time_stretch` in
  both clients). The vocoder is one algorithm in two variants, which the
  application, the API and the render's report name as such: the
  real-time one reads through a sinc of eight zero crossings and measures
  the formants' envelope every fourth window, the offline one sixteen and
  every window; their results measure within a hair of each other and are
  not the same. It starts anywhere, a few windows before the frame a
  reader locates to, from a phase reset. Its compression analyses windows
  no more than a quarter window apart (the hop made finer by powers of
  two), which brought a vowel transposed down from 4.1 to 3.0-3.9 dB. Its
  cost fell to about twice WSOLA's (2.1 against 1.05 % of a core a
  channel, stretched by 1.5; 4.1 with formants), from packing the heap's
  keys into integers, one rotation a bin for every channel's
  resynthesis, and the variants' settings.

- ✅ **A section copied carries the lane each track plays** *(left out of
  `X66`, 2026-12-09)*. A section's copy and delete act on the area of its
  span, which is each track's comp and its curves: the take lanes a track
  does not play are opened and closed with the time but get no copy of what
  they hold there, so the copied span has no alternates to comp from.
  Whether a section's copy is every lane's is a decision of the area's
  copy, which knows only the comp.
  **Done 2026-12-10**, decided as every lane's: a section's copy is the
  comp's, as before, and then each lane a track does not play, copied and
  pasted as though it were the one playing (`sections::alternates`), so
  each region is cut at the section's edges and written into its own
  lane, the lane that plays left as it was. The area's copy stays the
  comp's; a section is the one verb that copies every lane.

- ✅ **Sections and curve regions drawn where they are** *(left out of `X66`,
  2026-12-09)*. Curve regions are read on `Automation.regions` and are not
  drawn over the curve they cover, so a hand finds them by name. (The
  sections, the entry's other half, are drawn on the ruler since
  2026-12-10.)
  **Done 2026-12-10.** The sections are drawn on the multitrack's ruler,
  each a named box in a lane along the strip's far edge (the time ruler's
  `spans`), and the curve regions on their curve's row, each a named band
  in the same lane along the row's top (the multitrack's
  `curve_regions`), both stated by the projection in the axis' samples
  and corrected after any edit that moves them. Looking at the ruler
  showed the document's markers were not drawn on it either, nor was a
  marker a hand put there ever the document's: the ruler now states
  them, and its `"markers"` report is read back as the edits that place,
  rename or remove one.

- ✅ **Take lanes drawn as rows of the timeline** *(left out of `X66`,
  2026-12-09)*. A track's lanes are listed in the Arrange panel and comped
  by its buttons and the Track menu (promote the selection's span, play a
  lane, the next alternate); the timeline draws only the lane a track
  plays. Drawing every lane as a row under its track, where a drag over a
  lane's span promotes it, is the comping a hand expects, and asks how a
  track's height grows and what a box of a lane that is not played looks
  like. A group then shares its tracks' lanes shown, one more `EditLink`
  carried by the view as the height is (the design's "lanes shown", left
  from "A group shares no height, lanes, sends or inserts").
  **Done 2026-12-10.** A track's lanes shown are rows of their own
  under it, before its curves, each named in its header and as tall as
  half a track (the projection's `lanes` and `lane_clips`, the window's
  `lanes_shown`); their boxes are the track's boxes' drawing, the audio
  editor's view of a take placed, veiled since they are not what plays,
  and are never held, moved or reported with the track's. A header's `L`
  toggle and Track > Take lanes > Show or hide the take lanes are the
  `show_lanes` verb, the window's state, kept in the file's view as each
  track's `take_lanes_shown` (the view the format already had); a group
  shares it by `EditLink::Lanes`, in both clients' `LinkSet`. A drag over
  a lane sweeps the span to promote, its ends caught by the lane's box
  edges, and a click promotes the box it lands on; both report
  `"promote"`, which is the `promote` verb. A time range swept over lane
  rows names its track's content, as the track's row does.

- ✅ **A folder's row shows what it holds, and edits it** *(2026-12-11,
  landing `X68`)*. The field's editors draw on a folder's row an overview
  of the boxes of the tracks it holds, and an edit made there (a move, a
  split, a delete over a span) is made on every one of them; a folded
  folder is then still read and edited. Here a folder's row is empty. It
  needs the row to draw boxes it does not own, and an edit of them to be
  the tracks' own edits, which is what an edit link already does
  (`links::linked_regions`), so containment would act as a link set for
  edits, as the design's "folder selection" says.
  *Done 2026-12-11:* in the host, as the hand's: a folder's row draws its
  **parts** (`multitrack::parts`), each run of the boxes of the tracks it
  holds that overlap or touch, framed over its span with each box a bar
  in its track's band, folded or not. A press on a part holds every box
  in it and a drag moves them in time on their own tracks (the block
  move a held selection already makes, with no shift across the stack),
  so what leaves is the `"clips"` report and the edit is the tracks'
  own; a click leaves them held, which is what makes a split, a delete
  or a copy act on them all, and a sweep across the row takes the boxes
  its parts hold over the span. No region of a folder exists and no
  link set is made: the folder's containment, already on the wire
  (`folders`), is what the hold reads, and the owner widens it by the
  edit links and region groups as it widens any hold.
- ✅ **The audio editor's markers** *(2026-12-12, after `X75` made the
  markers one element of every ruler)*. The audio editor's ruler states
  none, since its take holds none. **What it takes:** markers on the take
  (`parts::Take`, so a history entry holds them as it holds the curves),
  stated with `TimeRuler::mark` and read back with
  `clausters_editing::markers::read`; kept in the file where a sound file
  keeps them -- a WAV's `cue ` chunk with its `LIST`/`adtl` labels, which
  a save writes and an open reads, so they leave the chunks a save loses
  (`on_disk`'s "holding more") -- and carried by the edits that move the
  take's time, as the region edges are: what a cut takes out goes, what
  is after it moves earlier, an insert pushes it later.
  *Done 2026-12-12*: a marker became a type of its own,
  `clausters_document::marker::Marker`, on seconds or on beats, and the
  shift of markers when time is taken out or put in one rule (`close`,
  `open`) in place of the multitrack's three copies. The take holds its
  markers (`Take::markers`), its ruler states them and reads them back
  as one step of the file's history, allowed while it plays; a cut and a
  paste carry them; an open reads a WAV's, RF64's or W64's cue points
  (`pcm::cue_points`) and a save writes them with a step of its own,
  `Step::Mark` (`pcm::write_cue_points`). Both clients drive them with
  `markers` / `set_markers`.
- ✅ **The notes editor's markers** *(2026-12-12, with the audio editor's)*.
  A roll's ruler states none: its OSC markers are events of the sequence,
  in a lane of their own, and not the ruler's named instants. **What it
  takes:** where a sequence keeps a named instant -- a standard MIDI file
  keeps them as marker meta events, which the file's merge already keeps
  untouched -- then the same statement and reading.
  *Done 2026-12-12*, with the audio editor's: a sequence holds its
  markers on its beats (`EventSequence::markers`), edited whole by a
  `markers` intent, which is what the roll's ruler sends; a Standard
  MIDI File reads and writes them as Marker events, and a save over one
  replaces its markers and keeps the rest (`merge`'s `remarked`), so the
  merge no longer leaves them untouched. The writer taking them moved
  the MIDI C ABI to v6. Both clients read and set
  `EventSequence.markers`.

- ✅ **The views follow the playing cursor** *(2026-12-14, the user)*.
  Nothing keeps the cursor in view while the multitrack or the audio editor
  plays: it walks off the window's edge and the lanes stay where they were.
  The field's convention is a mode of the transport, shared by every window
  over the same time axis: no following; **page**, the view turning a page
  when the cursor reaches the edge; and **continuous**, the cursor standing
  still (at the middle) and the lanes, the ruler and the take moving under
  it; and a hand that scrolls or edits suspends it until the next pass.
  What it has to settle: the mode as a verb both clients call and the tool
  and menu entry that call it, whether it is a window's or the document's,
  and what each editor follows when two windows show the same take. **Its
  drawing comes first**: a continuous follow scrolls the view on every
  frame, and the host has to draw that without drawing the window whole,
  which `crates/clausters-gui/PLAN.md` holds ("A time axis that scrolls on
  every frame", Future directions). Its design settled there that the host
  keeps the mode on a navigation group and moves the view itself, so the
  verb here sets a group's mode, and what is left to decide is whose state
  that is (the window's, or the document's, saved with it) and what a
  second window over the same take follows.
  *Done 2026-12-14.* Decided with it: the mode is **window state**, like
  the ruler's unit, recorded nowhere and off until chosen, and each of two
  windows over one take follows its own axis; the verbs are `follow_off`,
  `follow_page` and `follow_continuous` (`crate::follow`), choices of
  every window's scope shown in a View > Follow submenu of the audio
  editor, the multitrack and the roll, and both clients set it as they set
  the ruler (`follow` in Python, `follow()`/`setFollow()` in the web
  client). The window states the mode on its time ruler, a member of its
  navigation group (`TimeRuler::follow`, the axis' `follow` key), and the
  host moves the group's view from the transport on each tick
  (`Host::follow_heads`), holds it for the pass when a hand pans, zooms or
  drags on it, and tells the owner the view a pass left when the stop is
  set. The score editor has no time ruler and no mode. Until the scroll
  frame of `crates/clausters-gui/PLAN.md` ("A time axis that scrolls on
  every frame") is built, a view that follows continuously is drawn whole
  on every tick it moves.

- ✅ **The multitrack editor's file in modules** *(2026-12-19, closing the
  GUI's Y track)*. `crates/clausters-apps/src/multitrack/editor.rs` holds
  some four thousand lines before its tests: the state, the conversation with
  the window, the files, how an edit lands and what it is answered with, the
  picture and the selection. Some of it has left already, one file a subject
  (`editor/parameters.rs`, `policy.rs`, `region_verbs.rs`, the panels), and
  the rest goes the same way: the landing of an edit and its corrections
  (`landed`, `shown`, `moved_since`, `reached`) first, since they are what the
  next work touches; the files; the picture. **No behaviour changes**: the
  suites pass with no test edited, and a difference found between two copies
  is settled in a commit of its own. **Before** the GUI plan's `Y11`.
  **As it landed** *(2026-12-20)*: `editor.rs` keeps the outcome of a turn,
  the state and which widget's message is whose; `editor/landing.rs`,
  `gestures.rs`, `document.rs`, `sources.rs`, `files.rs`, `selection.rs`,
  `transport.rs`, `picture.rs` and `door.rs` hold a subject each, and the
  tests are `editor/tests.rs`. Every function moved as it was: the code
  before and after is the same but for paths and visibility, and no two
  copies differed, so nothing was settled apart.


- ✅ **The grid chosen from the toolbar** *(found 2026-12-20, by the user
  while deciding `X82`)*. The grid and the snap are preferences now, and the
  snap is a tool of the multitrack's and the roll's toolbars, but the grid's
  step has no control in any window: only a script's `grid` sets it. A
  chooser beside the snap tool, and the same steps as a View > Grid submenu
  of choice verbs, is what a hand uses while it works; the preference is
  only where a new window starts.
  **Done 2026-12-23.** Nine verbs, a step each from a whole note to a
  sixteenth triplet, in View > Grid and in a chooser beside the snap tool, in
  the multitrack and the roll; the preference reads the same table
  (`clausters_apps::grid`). The chooser shows the step in force, by a rule of
  the host for any button whose menu is a choice. A script's step that is none
  of them leaves none checked. **Explored 2026-12-23** by an explorer who
  arranged boxes on six grids and wrote sixteenths and triplets in a roll, and
  checked by another agent: nothing was found in the chooser, and what was
  there before is in "Found by use" here and in the GUI plan. Not looked at:
  the wheel, the sound, and a page in a browser.

- ✅ **A clock, and the selection's start, end and length** *(found
  2026-12-14, comparing the applications with the field's editors)*. The
  multitrack's clock is a label in seconds whatever the ruler counts
  (`MultitrackEditor::clock`), and the audio editor has none. No window says
  where its selection starts, ends or how long it is. Wanted in the
  multitrack and in the audio editor, and in the roll where it applies: the
  play cursor in the ruler's unit, and the three figures of the selection,
  each one typed over to put the cursor or an edge there; in the
  multitrack, the tempo and the meter at the cursor beside them. Each is
  the time field, a `number` that names the window's ruler. To settle: the
  toolbar or the status bar, a second clock in another unit, and the verbs
  both clients call (the cursor and the selection have theirs already).
  **Done 2026-12-23:** the clock and the three figures stand on the toolbar of
  the multitrack, the roll and the audio editor, each a `number` that shows a
  mark of the ruler's axis (`shows`, told it before each frame by the host,
  `host/concerns/times.rs`), so no application writes a clock and no verb was
  added: a time typed is the ruler's own locate or selection. The tempo and
  the meter stand beside the multitrack's clock. The status bar was left to
  what is under the pointer, and a second clock in another unit waits for
  somebody who asks for one. Explored in the three applications; what that
  confirmed is fixed, and is in the commit "Times: what exploring the clock
  and the figures turned up".

- ✅ **The markers as a list** *(found 2026-12-14)*. Markers are seen and
  edited on the ruler alone; the multitrack's Arrange panel lists the
  sections, the snapshots and the take lanes, and not them. A `table` of
  number, name, time and color in the multitrack and in the audio editor:
  a click puts the cursor there, a name and a time are edited in the row,
  and the ones chosen are removed together. One component for both
  applications, over the marker verbs there are.

  *(done 2026-12-23)* View > Markers in the multitrack, the roll and the audio
  editor: a panel with the ruler's markers, which is a `table` that shows a
  ruler's (`shows` `"markers"`). The design is in `docs/decisions/gui.md`, "The
  markers' list is a table that shows its ruler's".

  Explored with the clock and the selection's figures by two musicians' tasks,
  one in the multitrack and one in the audio editor and the roll, each verified
  from fresh sessions. Fixed in what it touched: the text under a field typed in
  place, the click that left one, a time before the start, the words of the
  status line, the marker followed when its card moves it, and the markers
  chosen kept when the window is drawn again. Fixed in what was there before: a
  panel shown after the pointer had crossed the work opened at half the window,
  a new empty file could show the sound of the one before it, and the roll's
  position cursor went back to the start when a panel was shown. Settled: a cut
  takes a marker at its very start, as it takes what starts there.

  Not seen by an exploration: the wheel over a time, the sound, and what a
  partial redraw leaves.

- ✅ **A fade's shape chosen by hand** *(found 2026-12-14)*. A `Fade` has a
  shape and a curvature, a script writes both, and a hand changes only the
  length. Wanted: the shape in the menu over a fade and in the inspector,
  the curvature bent on the fade itself as a curve's segment is, and an
  editor of a crossfade that shows both sides over their waveforms and plays
  the crossing. The first two are fields of an edit that exists; the editor
  needs a design: a dialog or a panel, whether it is a view of the two boxes
  or a copy until accepted, and shapes kept by name.

  Built 2026-12-23. Its exploration, on the build of `4c865f38c`, found the
  following, each confirmed from fresh sessions. Paths are under `multitrack/editor/` of this crate
  unless named. What it found of a cut inside a fade is settled
  (`docs/app-behavior.md`, "A cut inside a fade makes new ones").

  - A corner or a slope dragged in the panel states the box's other fade too,
    which then never crossfades: `crossing_alone` (`crossfade_panel.rs`) writes
    both effective fades into its copy.
  - The inspector's shape lists, and its Color list, show their first entry or
    the last one chosen and not the held box's: `inspector_props`
    (`regions_panel.rs`) sends `index` as a float, which `choice` refuses.
  - The panel misses a crossing that appears or goes while the same box stays
    held, by a drag, an undo or a redo: `crossfade_corrections` answers nothing
    where nothing crosses, and only `marked` recomposes the window.
  - The panel shown again, or on its first crossing after the sentence, shows
    the whole timeline: `crossing_framed` is kept as told when the panel is
    hidden, and is marked before the view is on the screen.
  - The secondary button over the fade out of the box underneath offers the
    upper box's Fade In: the host's `fade_under` looks only at the topmost box,
    where a press asks the curve under the pointer first (`curve_at`).
  - "Bent" chosen in a list replaces a shape, an S-curve by a line. **A design
    error**, small: a state is offered as a choice.
  - `Shift` with a drag does not pan the panel: a `fixed` multitrack takes
    every press no fade took.
  - In a window 560 high the panel covers the tracks but for a few pixels, its
    height being a constant. Seen, and held against no rule yet.

  That no box is drawn as held after Duplicate is an entry of its own, "A copy
  made by Duplicate is held by the application and not by its window".

  **Closed 2026-12-24**, the eight fixed. The panel is two pages, the crossing
  and the sentence, both in the window from the start, so whatever makes a
  crossing appear or go corrects it and nothing composes the window for it; its
  copy states each box's own fades; its view is put on the crossing each time
  the panel is shown. `Choice` reads a whole number however it is written, and
  its index and its options in any order. "Bent" is in a list only while it is
  what the fade is. The secondary button asks the fade's line before the box, as
  a press does, and `Shift` pans a fixed view. A band that fills itself with
  what it shows covers half the work at most until a hand sizes it, and the
  tracks of a fixed view share the height it has (`docs/app-behavior.md`).

- ✅ **Tuplets when a roll is converted to notation by hand** *(2026-12-23,
  exploring the grid without a screen)*. The grid writes triplets in a roll,
  and a page reads them only where a script passes `tuplets`: File > Convert to
  Notation has no field for it, so a bar of eighth triplets comes out as
  sixteenths. To settle: whether the form asks which tuplets are read, or the
  reading finds them (`clausters-notate`).

  **Built 2026-12-23, closed 2026-12-24:** the form asks, with a "Tuplets"
  field, and opens with the tuplets every note already starts on; a reading
  still finds none by itself. Both clients' conversion takes `tuplets`. Tried
  in use from a script: triplets drawn on the grid, alone and beside
  sixteenths, open the form on "Triplets" and are converted where they stand,
  and the page read from such notes writes their brackets, a sextuplet as two
  triplets. What it turned up is the manual's: a line all at one velocity is
  written with no dynamic and comes back an `mf`, which it did not say.

- ✅ **A track's send to its parent, turned off** *(the user, 2026-12-12,
  landing `X70`)*. The field's editors give a track two independent ways
  out: its send to its parent (the group that holds it, or the master) and
  its sends to other tracks' buses; a track in a group can stop feeding the
  group and still be heard elsewhere. Here a track's `output: None` is its
  parent, and the master has no bus to name, so a track a group sums is
  sent to the master only by leaving the group (the routing refuses the
  rest, `X71`). What it has to settle: a switch on the track (its parent
  send on or off) against an output that may name the master; how the
  mixer's strip and the routing grid show it; what a nested group's own
  parent send does to the submix.
  **Done 2026-12-24:** the second, with no switch: a track's output is its
  parent (the group that sums it, else the master), the master by name, a bus
  or none (`routing::Output`), and its sends are its own whatever it says. The
  strip's choice lists the parent first by what it is, the routing grid refuses
  no press, and a group inside a group sends its submix by the same choice. A
  solo and a plan follow it. `docs/decisions/apps.md`, "A track's output is one
  choice, its parent among them".

- ✅ **The loudness of a master past stereo, and its integrated reading**
  *(left out of `X66`, 2026-12-09)*. The master's LUFS meter measures a pair
  (the `Lufs` UGen); a master past stereo has none, since its channel
  weights are its layout's (a surround's 1.41), which the multitrack does
  not state. The integrated loudness and the range of a pass need a reset
  where the pass starts and a reading the window asks for at its end.
  **Done 2026-12-24:** `Lufs` measures a list of channels by the weights of a
  layout of that width and reads the integrated loudness and the range too,
  both restarted by a reset; the master of any width has the four readings in
  its strip (M, S, I, LRA), the last two a pass's
  (`mixer::loudness_def`). `docs/decisions/apps.md`, "The master's loudness is
  measured by its width, and a pass at a time".

- ✅ **A track's instrument chosen by hand** *(found 2026-12-14)*. A track
  of notes plays its `instrument` (a def's name) and only a script sets it;
  the inspector and the mixer show no field for it and no verb writes it.
  What it has to settle: the chooser (the effects' browser over the defs
  that play notes, a hosted plugin's instrument among them), and where it
  stands in the strip.
  **Done 2026-12-24.** The instrument is what an effect is: a def with values
  of its own and, for a plugin, what makes the def again. It is written as the
  def's name while it is nothing more, so the files and scripts there were
  read the same. It is the first row of its track's chain in the effects'
  panel, chosen in the same browser at its instruments, and a button of the
  strip over the effects' opens the panel there; a track that holds only
  samples, or is fed by a bus, shows neither. A synth's def is made for each
  note, with the track's values under the note's own; a hosted plugin is one
  node of the track's, heard through a strip in the slot a bus is read by.
  The verb is `set_instrument`, and the chain's verbs reach it as the effect
  `0`. A curve over one of its controls is offered nowhere yet. Found on the
  way and fixed: an offline session did not wait for its plugins, so it heard
  silence (`OscServer::drive_offline`).

- ✅ **The history as a list** *(found 2026-12-14)*. Every entry of a
  document's history has a label and no window shows them, so going back ten
  steps is ten undos. A panel of the entries with the current one marked,
  where a click goes to that state, in every application. To settle: the
  verb that goes to an entry in one step (one turn, one picture, sounding
  once), and what the list shows where two windows share a history or the
  undo order covers several documents. Keeping the history past a close is
  "Application crash recovery and persistent undo", which this does not wait
  for.
  **Done 2026-12-24.** View > History in the audio editor, the multitrack, the
  notes and the score editors: one panel (`clausters_apps::history_list`), its
  rows the context's, told to every window over the order when they move. The
  verb is `go_to_state:<entries>` (`Direction::To`), `go_to_state` in both
  clients with `history_entries` and `history_state`. Settled: a state is how
  many entries are done there and is reached in one step; a list is the order
  its window's undo walks, so two windows over one history show one list, and
  an order over several documents says in a column which each entry changed.
  Seen on the way: every edit of a multitrack's boxes was called "edit the
  clips" and every one of a roll's notes "edit the notes", so a list of them
  said nothing; an entry that states a list whole is now named by what was
  done to it (`clausters_editing::multitrack::named`, `notes::named`).

- ✅ **A list of the tracks, and tracks hidden** *(found 2026-12-14)*. A
  group or a folder folds; no track can be hidden by itself, and a long
  multitrack has no index. A panel with the tracks as a tree (the `table`
  draws one): name, kind, color and whether it is shown, where a track is
  held, reordered and gone to. To settle first: whether hiding is the
  window's or the document's, whether it hides the row, the mixer's strip or
  each by itself, that a hidden track still sounds and how the window says
  so, and whether what is shown is kept by name.
  **Done 2026-12-24.** View > Tracks: a `table` whose rows are the tracks under
  what holds them, each with its color, its kind and a check. A row chosen holds
  its track by its header and brings it into view (`hold_tracks`), a row dragged
  is put before another, in its folder (`move_tracks`, over
  `routing::move_before`), the check hides or shows (`hide_tracks`,
  `show_every_track`), each a verb and a member of both clients. The table
  gained a row's `check` and `color` and the `drops` prop. Settled: hiding is
  the document's (`Track::hidden`), undone and saved; it takes the row and the
  strip together, with what the track holds; the track sounds as it did and its
  row in the list says so, dimmed; nothing is kept by name, since a folder names
  a set.

- ✅ **A group's sum and its minimap, views of one track** *(the user,
  2026-12-12, landing `X74`)*. A track that holds others has two views of
  what it holds: the **minimap** (a strip per box in its track's band) and
  the **sum**. Today the view follows the kind, a folder its minimap and a
  group its sum, and the sum is a row per channel adding the peaks of what
  sounds below the group, each at its gain and its track's fader
  (2026-12-18): an added peak, not the peak of the mix, and blind to a
  mute curve and to an effect. What it has to settle:
  the two as alternatives a hand switches on any group or folder, as a
  take's waveform and spectrogram are (whose state, which verb in both
  clients); and the sum's peaks read from the mix itself, rendered or
  measured as the group plays, rather than added from the boxes' peaks.
  **Done 2026-12-24.** The two are views of any group or folder, the window's
  state as a fold is: `folder_view` in both clients, the Track menu and the
  row's own (the `summed` prop). `measure_sum` renders what reaches the group
  (`render::measured`: its tracks after their strips and what is sent to it,
  before its own effects and fader) into the window's working folder, and the row
  draws that take while the job is still the same one (the `sums` prop).
  Rendered on request rather than measured in play or after each edit; why is
  in `docs/decisions/apps.md`. Found on the way and fixed: Freeze, Unfreeze and
  Convert between group and folder, asked from the menu bar over the tracks
  held, were taken by the tracks as a header's menu with no track, and refused;
  and a render into a folder with no `peaks/` yet failed.

- ✅ **A file heard before it is added** *(found 2026-12-14)*. The file
  dialog lists files as any program's does, with nothing about their sound,
  and one is heard only once it is in the multitrack. Wanted: the length, the sample
  rate and the channels of the file chosen, and a play and a stop for it at
  a level of its own, outside the multitrack's transport and history. To
  settle: which engine plays it where a dialog has no application behind
  it, and whether it can follow the multitrack's tempo.

  **Done 2026-12-24.** A dialog that opens sound files has a row under its
  list: the rate, the depth, the channels and the length of the file
  selected, a play and a stop (`Ctrl+Space`) and a level. The applications'
  engine plays it wherever the dialog stands, a script's window included,
  opened when a sound file is first selected
  (`clausters_app_engine::listening`): the audio editor's playback over its
  reader of a take, on a transport of its own. The playback has a level for
  it (`AudioEditorPlayback::set_level`, the output's `level`). It follows no
  tempo. What sounds is what is selected, so another selection and the
  dialog's close stop it. A page's host without the applications has no row.

- ✅ **Notes written on a track** *(found 2026-12-14)*. A free text per
  track, saved with the multitrack and edited in the inspector or in its
  strip. `Track` has no field for it, so it starts in the document crate and
  reaches both clients.

  **Done 2026-12-24.** A track has a `comment`, free text of as many lines as
  it takes, saved with the multitrack. It is written in the inspector, under
  the boxes' fields, for the one track held, or by `comment_track` in both
  clients; on the structure it is `Track.comment`. It is an edit of its own
  (`SetComment`) and not the tracks stated whole, so that typing it makes
  nothing that sounds again. What is typed in one go is one entry of the
  history.

- ✅ **A process edited in a panel of its own: the gain envelope first**
  *(the user, 2026-10-25, after trying the gain envelope from the Process
  menu)*. The gain curve is not a second body the hand chooses beside the
  take, as *Edit audio* and *Edit gain envelope* now make it: it is a
  separate view for one edit, with its own actions and its own overlays,
  entered to edit the curve and left by applying or cancelling it. As a
  mode beside *Edit audio*, going back with *Edit audio* leaves the curve
  shown, and only an apply puts it away. The shape the user proposed:
  Process holds one entry, *Edit gain envelope*, which shows the curve over
  the waveform and opens a **side panel**, as image editors dock the
  options of the tool in hand, beside the file list the window already
  has. The panel holds *Apply*, *Reset* and *Cancel* and a check that
  previews the curve on what is heard (the effect heard live before it is
  applied, the entry above). The same panel is meant to hold any other
  process's options, so it **needs more planning before it is built**: what
  a panel is to the host (a widget of the window, docked, shown and hidden
  by the application), what a process states to fill one, how a panel's
  actions read as the application's verbs both clients call, and what
  leaving the view without applying keeps. It also settles the Process
  menu's open question of one Apply per kind of edit (*The audio editor's
  Edit menu names one entry per kind of edit*, below). Part of the answer
  exists since 2026-10-25: a panel is a column of titled sections beside
  the work (`crate::panels`, shared by the score editor's palettes and the
  audio editor's spectrogram settings), its widgets named by the
  application, numbered by the caller with the dialogs' and read as the
  application's verbs; the spectrogram settings are the first one the
  View menu shows and hides. *Since 2026-12-09 (`X65`)* a process's
  options have a panel: Process > Processes docks the effects' browser and
  chain beside the take, its list applied by *Apply processes*. *Since
  2026-12-13* the gain envelope has a section in the same column beside
  the take, where the spectrogram's settings and the processes stand too,
  as the multitrack's column right of its tracks: Process > Gain envelope
  shows the curve and the section, which holds its Apply. Its preview,
  its Reset and its Cancel are this entry's still, and the shape is
  provisional: the user means to revisit it.

  **Done 2026-12-24.** A process set before it is rendered is **in hand**
  (`audio::editor::in_hand`): the gain curve, or the list of effects, one at a
  time, and its panel is where it is worked. The head of the panel is the same
  for every process, Hear, Apply, Reset and Cancel, and each is one verb of
  the window whatever is in hand (`hear_process`, `apply`, `reset_process`,
  `cancel_process`), which both clients call. Showing one's panel puts the
  other's away, which the two standing one under the other did not. Leaving
  without applying is Cancel, which resets the process, or the panel hidden,
  which keeps what was set.

- ✅ **The audio editor's Edit menu names one entry per kind of edit**
  *(the user, 2026-10-17, reading the menu after the gain envelope and its
  preview)*. Edit holds *Apply gain envelope* and *Remove effect* beside
  *Preview on* and *Preview off*. Neither scales: a menu cannot grow an Apply
  for every kind of processing a take admits, and *Remove effect* (free the
  preview's insert, its node and its buffers, keeping the unapplied curve)
  names a resource the reader never placed and reads as undoing an edit.
  Unresolved, and a design before it is a fix: what an applied process is in
  the editor (a curve, an insert, a chain), the one verb that renders whichever
  is pending into the take, and whether the preview's insert is a resource a
  menu shows at all or the preview switch's own business.
  *Settled 2026-10-21:* the preview is one switch, *Preview edits*, ticked
  while on; freeing its insert left the menu and is the script call
  `free_preview` (it was `remove_effect`, which named a general effect while
  a file holds exactly one, the preview's, and took no argument saying which).
  Several effects per file need identity -- an effect in the file's chain,
  with its own insert, bypass and free verbs -- and are part of this design.
  Still open: the one Apply. *Since 2026-10-23* the menu has no preview
  entries: the gain envelope's preview was removed (the turn to disk's
  eighth decision), and Edit holds only *Apply gain envelope*. *Since
  2026-10-25* the gain curve's entries (*Edit audio*, *Edit gain envelope*,
  *Apply gain envelope*) are in Process beside *Reverse*, so Edit holds no
  process; the one Apply is still the open question. *Since 2026-12-09
  (`X65`)* Process also holds *Processes* and *Apply processes*, an Apply
  for a list of effects in a panel; whether the gain envelope becomes a
  process of that list, so one Apply renders both, is what is left.
  *Since 2026-12-13* *Edit audio* and *Edit gain envelope* are one switch,
  *Gain envelope*, which shows the curve and its section of the panel,
  and the section's Apply is the menu's *Apply gain envelope*.

  **Done 2026-12-24**, with the entry above. There is one Apply, of the process
  in hand: the curve stays the take's automation, with its points in the
  history, and the list of effects the window's, so neither became the other;
  what they share is how they are worked. *Apply gain envelope* and *Apply
  processes* left the table of verbs, and a script still renders either with
  no panel shown (`apply_envelope`, `process`).

- ✅ **An effect heard live before it is applied** *(the user, 2026-10-23,
  removing the gain envelope's preview)*. An effect that runs in real time
  can be heard on the take as it plays and then rendered into it, with
  nothing drawn or with a graph animated as it plays (the spectrum an
  equalizer leaves). The play graph keeps its insert slot (`fx`) for it.
  "Preview" names this badly, since it also reads as a picture; the name is
  part of the design. What it has to settle: which effects, how one is
  chosen and set, and how its render takes over from what is heard (the
  server plan's "An effect applied from its preview is heard twice for a
  moment" holds one way, should it apply). *(2026-12-07, `X62`)*: the
  browser, the chain and the effect's panel are built
  (`clausters_apps::effects`) and the strip's chain is
  `mixer::with_effects` over the server's open slot, so what is left is the
  play graph's chain and the render; `X62`'s clause "the same browser and
  panel open from the audio editor" is this entry's acceptance now.

  **Done 2026-12-24.** The process in hand is heard on the take as it plays,
  and its name on the screen is **Hear**. The list of effects is inserted on
  the play graph by the chain a multitrack's track has: the same slot
  (`mixer::with_effects`), the same reconciliation (`Instance::chain`, through
  `AudioEditorPlayback::set_chain`) and the same fit to the bus (`fit_chain`),
  so a value moves with nothing made again and a bypass fades. The gain curve
  is heard by the reading of the take (`HeldTake::gain`), with the shapes the
  render uses. A plugin's own editor opens over the effect as it sounds, and
  the render plays it in the state it was left in.

  How the render takes over from what is heard is settled by the rule that a
  file is not edited while it plays: Apply is refused until the take stops, so
  the two never overlap, and a list applied stays in its panel with Hear off.
  Moving the curve's points is no edit of what plays, and is allowed while it
  does. A graph drawn over the effect as it sounds is the equalizer's curve's
  entry (GUI plan).

- ✅ **An effect's presets kept by name** *(2026-12-07, landing `X62`)*. A
  preset is an effect's settings (`Effect`'s values and state); the panel
  copies and pastes them between effects of one def. A library of them by
  name, kept with the def store as the field keeps them per plugin, is
  what is left: where it lives, how a plugin's own presets are listed
  beside it.

  **Done 2026-12-24.** A preset is of a def: a file,
  `presets/<def>/<name>.json`, in the data folders the def store is over, the
  project's first (`clausters_document::multitrack::presets`), written and
  read through the engine the application holds, so every window and both
  clients find the same ones (`presets`, `save_preset`, `load_preset`). It
  states every control of the def, defaults included, and a plugin's state as
  its node is in it. The panel lists them under the chain, and the one shown
  is read off the effect's values rather than remembered.

  A plugin's own presets are listed after the kept ones where its format says
  them as a parameter: a VST3 program list, whose steps discovery now names
  (`Parameter::PROGRAM`); choosing one sets that control. A CLAP plugin's
  are files its factory lists, which the plugin host does not read
  (`crates/clausters-server/PLAN.md`, Future directions).

  Found with it: settings pasted onto a plugin that sounded left its node in
  the state it had. A state a hand gives now reaches the node, and so does
  the undo of it (`restore_plugin_states`).

- ✅ **An effect fed by another track: the sidechain** *(found
  2026-12-14)*. The engine aligns a main and a sidechain input (`J8`) and a
  plugin declares its sidechain buses (`J3`), but an effect in a strip's
  chain reads only its track: nothing names a bus or another track's send
  as its second input. What it has to settle: the send that feeds it (a
  send whose destination is an effect, or a bus the effect names), how the
  routing grid and the effect's panel show it, and the order the plan gives
  the two tracks.

  **Done 2026-12-24.** A def says it has a second input of audio, whatever its
  family: a control named `sidechain` in a SynthDef or a GraphDef, `declare
  sidechain "1"` for the last inputs of a FaustDef, a plugin's first input that
  is not its main one. The server tells it with the def (`/def_query`), an effect
  names the bus that feeds it (`Effect::sidechain`) and the plan binds it there,
  folded where the widths differ. The effects' panel offers the buses and the
  tracks, a track by a send before its fader to a bus of its own, one edit
  (`set_sidechain` in both clients). The send shows in the strip and in the
  routing grid as any other, and the order of the tracks is the server's, by the
  buses each reads and writes. Why a bus and why before the fader:
  `docs/decisions.md`, "An effect listens to a bus, and a track feeds it before its fader (2026-12-24)".

  Found with it: a preset kept a plugin's ports among its controls, so loading
  it would have disconnected the plugin; and the panel showed them as sliders.

- ✅ **A roll may need its tempo and its barlines as parameters** *(the
  user, 2026-10-06, hearing the page of a sequence against the rolls over
  it)*. A sequence carries its tempo map as data and a roll reads it; one that
  states none is played and drawn at a beat a second, and nothing on `edit` or
  in the roll's window says another. And a roll rules its grid in beats: it
  has no meter, so it draws no barline, while the page of the same sequence is
  barred. Open, and the user's to say which was meant: the tempo and the meter
  as options of `edit` for a sequence that states neither, controls of the
  roll's window that edit what the sequence holds (its map, and the meter of
  its `notation` section, which a page already reads), or both -- and what the
  page of that sequence writes, since an engraver counts 120 quarters a minute
  where a score states no tempo and a page says its tempo with a mark.
  *(The user, the same day: the bars may stand on the roll's ruler, where it
  already counts them -- but the meter has to be able to change along the
  roll as it does on a page. So what the ruler reads is not one meter but the
  page's own grid, its meters by measure, which the sequence's `notation`
  section holds and a reading already takes.)*
  *(2026-11-08: the meter half, the bars on the ruler read from the page's
  grid, is `X35.1`; the tempo half stays here.)*
  **Done 2026-12-24**, as controls that edit what the sequence holds and no
  option of `edit`, which would be a second tempo: View > Tempo and meter, and
  the verbs under it. The page writes only the tempo marks written on it, and
  is played on the sequence's map ("A tempo is written at a beat and a meter at
  a bar, in a panel", `docs/decisions/apps.md`).

- ✅ **The tempo and meter maps edited by hand** *(found 2026-12-14)*.
  Only a script (`retempo`) or a MIDI file's import writes the maps; the
  window has no verb, ruler row or dialog for them, so a hand cannot set a
  tempo at all. Any writer goes through `beats::retempo`, which moves the
  regions fixed on beats. What it has to settle: a tempo and a meter row
  on the ruler, or a dialog over the maps' breakpoints; the verbs both
  clients call; a ramp drawn as a curve or typed.
  **Done 2026-12-24**: a panel the multitrack and the roll share, with the
  changes as rows and the fields of the one chosen (a ramp is a switch, not a
  curve drawn), over `set_tempo`, `remove_tempo`, `set_meter` and
  `remove_meter` in both clients. The rule of a change is
  `clausters_document::multitrack::counted`.

- ✅ **A metronome and a count-in** *(found 2026-12-14)*. Nothing sounds
  the beats while the multitrack plays, and nothing plays bars before a
  pass. What it has to settle: what sounds them (a def of the catalog, on
  a bus of its own that a render leaves out), its switch in the transport,
  and the count-in and pre-roll beside recording, above.
  **Done 2026-12-24**: a click on a lane of the transport, straight to the
  device, in the multitrack, the roll and the score; the count is a transport
  that rolls the editor's, and the pre-roll a start before the place.

- ✅ **Recording into the multitrack** *(found 2026-12-14, reviewing the
  multitrack for what it lacks)*. A track states its `record_inputs` and
  the multitrack a `punch` span, and nothing reads either: there is no
  record arm, no record entry in the transport, no take written while the
  transport rolls, and the header's **R** and **I** from the closed track's
  list of names ("Groups, selection and menus") were never drawn. The
  server plan's "Recording, monitoring and playback aligned as one model of
  the transport's latencies" is the engine's half; this is the
  application's. What it has to settle: arming a track and recording safe,
  the record verb both clients call, where a take is written in the
  project's folder and how it lands (a region on the active lane, a new
  lane per pass, a loop's passes as lanes), the punch read on the
  transport's axis, input monitoring (off, auto, on), and how a box of
  notes records through the same verb as the notes editor's `X3.10`.
  **Done 2026-12-24**: `record`, `arm`, `record_safe`, `monitor`, `punch`,
  `count_in` and `pre_roll` in both clients, the header's R and I, and the
  span drawn as it is written. A take is a file in the multitrack's `audio`
  folder and lands on the track, or on a lane of its own where the track holds
  something, each pass of a loop on one. In a page the input is the
  microphone, asked for when a track is armed. The why is in
  `docs/decisions/apps.md`, "A recording is lane messages at one sample, and
  lands by what the device states". Left open: "A recording does not count
  what the plugins add", and a box of notes, with `X3.10`.

- ✅ **A region of the spectrum as a sound of its own** *(2026-12-24, with the
  spectral selection; done 2026-12-25)*. A region was edited where it is and
  nothing else: cut, copy, a process and a play took whole stretches of time, and
  the first three were refused over one. What was missing was one thing, the
  region **isolated** as samples, and three uses of it: heard alone as the take
  plays, copied to the clipboard, and measured, its level and its energy.

  **What it said and was not so.** The energy was left out of the spectral
  selection because, it was written then, "the host holds no samples of a
  summarized take". It is the *view* that holds none past its summary: the
  samples are in the files the take reads, which the host reads (`host::disk`)
  and every edit renders from. The energy was left out for its extent and not
  because it could not be had. And the region was to be the take less the take
  with the region erased; an erasure leaves the background's level, so a region
  of steady noise would have isolated to silence.

  **What shipped.** `/buffer_spectral` takes `isolate`, what a cut of the region
  takes out (`docs/decisions/engine.md`, "A spectral edit is an optimization over
  the sound, not a product over its cells"), and the audio editor renders it once
  into a file for the three uses (`src/audio/editor/alone.rs`): Process > Hear
  region alone, Copy and Cut, and Process > Measure region, in the Spectral edit
  panel and the status bar; `hear_region`, `measure_region` and
  `region["statistics"]` in both clients. The rules are in `docs/app-behavior.md`,
  "A region alone is one sound, whatever is done with it".

  **Measured when asked, by decision.** D5 put the energy beside the region's
  time and band as it is selected. A selection says its time and its band and no
  more: a measure is read at a moment, to compare one region with another or to
  see how far it may be raised, and nothing is read from it while the hand
  sweeps. The window shows the peak and the RMS; the energy, which is the RMS
  and the length together, is `measure_region`'s and a script's.

  **What was to settle.** A paste lands at the position cursor as any other does,
  the sound before the region's own start included; a mix puts that start at the
  cursor, so a region mixed where it was taken from is the take again. And a
  process over a region stays refused: it is copied into a file, processed and
  mixed back, each step in the reader's hands.

  **Measured in the application**, over tones of 1 and 5 kHz: the region's RMS is
  within 0.01 dB of its tone's; heard alone the output's peak goes from 0.150 to
  0.050, the 5 kHz tone's own; and the region cut and mixed back leaves the take
  within 6e-9 of what it was.

- ✅ **The grid drawn down the views, and the tempo and the meter on the
  ruler** *(2026-12-25, the user, asking whether the Tempo and Meter panel is
  the whole project's and noting that the bars were seen only on the ruler)*.
  The maps belong to each multitrack and to each roll, with any number of
  changes; what was missing was seeing them over the work.

  **The grid.** The multitrack and the roll draw a line where each bar starts
  and a fainter one at each step of the grid, behind what they hold
  (`clausters_gui::host::grid`); the roll's own bar lines went away for
  it. They thin out by the zoom alone, never nearer than the ruler's ticks.
  View > Grid lines is the window's own, on at first, a preference of each
  application and `grid_lines` in both clients.

  **The changes.** The ruler has a lane for them, with the panel's rows in the
  panel's order (`clausters_gui::host::changes`): a click chooses one, a double
  click opens the panel on it, a drag moves it, and the ruler's menu edits it
  or takes it away. The panel stays the full list, and a hand on the ruler is
  read into its verbs (`TempoPanel::on_ruler`). A tempo lands on the grid
  while snapping is on, a meter on a bar.

  **Found on the way, and fixed.** The snap counted the steps of the grid from
  the first beat of the timeline and not from each bar, so after a bar of 7/8,
  or with a step longer than a beat in 3/4, an edit landed off the lines that
  are drawn now. One count is asked by the snap, the quantize, the split at the
  grid and the lines (`clausters_core::timing::counting::BeatGrid`), and
  `TempoMap::snap_secs` is gone. And a marker or a section's edge dragged by
  the side of its tag jumped to the pointer: what the ruler carries moves from
  where it was taken.

- ✅ **MIDI ports for each application** *(found 2026-12-29, choosing the MIDI
  input of a track and of a roll)*. The server has a port of its own and the
  applications share one, `clausters-gui`: another program that plays into it
  reaches the multitrack and the roll alike, and a track tells one program from
  another and not two streams of the same one. Two things hold in every case
  below: **a port says whose it is**, the server's or the applications', in a
  patchbay and in the menu that chooses an input, since the two take MIDI
  apart and a keyboard wired to the wrong one is heard by nobody; and a port
  is made at any moment, so **more are made as they are asked for**, and one
  made stays until the program quits or it is freed. The ways to do it:

  1. **Ports a person makes and names**, in the preferences: each is one more
     name in the list a track or a roll chooses its input from, made from that
     same list and opened again as the host starts. `clausters-gui` is the first. It
     needs no new rule in a track, a roll or a file, and it is the way
     **recommended**.
  2. **A port for each application**, `clausters-multitrack` and
     `clausters-notes`, always there. Nothing to set up, and two tracks or two
     rolls still share one.
  3. **A port for each window or track.** It says the most in a patchbay and
     comes and goes with what is open, which loses the wires made by hand.

  To settle: whether the list is the program's or the project's; what two hosts
  on one machine call their ports; whether the devices are wired to the first
  port alone; and whether the applications get ports to play out of, which they
  have none of. A page makes no port, so there the list is the browser's.

  *Closed 2026-12-31 with the first, widened:* fixed ports, inputs and outputs,
  that the preferences make, name and close, and a port each way for each
  device, one set for all the applications; the server's are fixed as it boots,
  by `--midi`. A track, a box, a roll and a score choose an input and an output
  among them ([the
  decision](../../decisions/apps.md#a-midi-port-is-of-the-program-that-takes-it-and-the-fixed-ones-are-preferences-2026-12-31)).

## Found by use: the entries that were fixed

- ✅ **The multitrack's score boxes come out** *(2026-11-09, from the
  user's decision in Future directions, "Whether the multitrack keeps its
  score boxes")*. The View menu's *Notes as scores*
  (`clausters_editing::verbs`, `notes_score`), the multitrack editor's
  pages, its engraver and `refuse_pages`
  (`clausters_apps::multitrack::editor`), the host's binding of an engraver
  to a multitrack window (`crates/clausters-gui/src/host/audio_app.rs`), the page a
  box opens in, their tests, and the step of `editors/edit_multitrack` that
  shows it, in both clients wherever they name it. A box of notes is drawn
  as a roll and opens in the notes editor. Taken out so that it can come
  back: the engraving stays the score editor's, and what the box used
  (`Transcription::of`, the anchors) stays where the score editor uses it.
  *Done 2026-11-09*: the View menu's two notes entries, the editor's
  `notes_view` and its pages, the engraver it was handed, the host's page
  window over a box and its proportional drawing, the clients'
  `notes_view`/`notesView`, and the widget's `notes_view` and `scores`
  props are gone; a double click on a box of notes opens its roll. The
  reading a box used (`Transcription::of`) stays with the score editor,
  and the proportional drawing is in the history if the boxes come back.

- ✅ **A failed endpoint walk leaves unissued steps queued** (2026-10-30,
  reading the document-store adapters). `clausters_editing::run::Runner`
  deliberately releases its queue after a refusal; its
  `a_refused_command_releases_the_queue_with_its_reason` test preserves
  that low-level policy. Python `run_steps` and web `runSteps` raise on
  failure without retiring the unissued tail. Reusing that runner can then
  dispatch the previous batch's remaining sends before the new work.
  Keep the raw runner's policy explicit and give the aborted endpoint walk
  an explicit retirement boundary. **Acceptance:** reuse one runner after a
  refused render, store and server wait; none of the failed walk's unissued
  messages goes out, and independent queued work follows its stated policy.
  *Fixed 2026-11-02.* `Runner::retire` (the JSON door's `retire`) drops
  what is left unsent, the awaited step included; Python `run_steps` and
  web `runSteps` call it on whatever ends a walk early, so a runner is idle
  after a failure. The raw runner still releases its queue on a refusal,
  which the host's shared queue relies on, and the policy is written on
  `Reply::Refused`. Tested in the runner and in both clients over a
  refused wait, a failed store and a failed render.

- ✅ **The audio meter is corrected while the window does not draw it**
  (2026-10-21, the eye pass over the editor with no file). After a file is
  closed or opened, the `playing` answer corrects the meter widget with
  `{"bus", "channels"}` (a negative bus for a file not playing) when the
  window was drawn without a meter, and the host warns `/gui_set <id>: no
  such widget`. Reproduced on the Python client's fake host by closing files
  and opening one again; the correction should follow whether the window
  drew the meter. *Fixed 2026-10-21:* a switch of focus read the meter
  before the playback was told the file viewed, so the window was drawn
  without one; the client now tells the playback first, and the editor
  corrects only a meter it drew.

- ✅ **The other applications that open files open without one and outlive
  their last** (the user, 2026-10-21, in the X21 eye pass: an editor is an
  application that opens with no file, and closing the last file does not
  close it; this holds for other applications too, though not all). The rule
  is in `docs/app-behavior.md`; the audio editor keeps it. Pending where an
  application holds files or documents of its own: the score editor (it
  opens, saves and closes MEI files, in the standalone host too) and the
  multitrack where it holds a session file. It does not apply to an editor
  over a structure a client handed it (the notes and points editors, a GuiDef
  panel). Port with `X25`, reusing the audio editor's shape: an `empty` open,
  the window's own verbs answered and the rest refused with `no file is
  open`, and a `binding` the clients unbind.
  **The score editor keeps it since 2026-10-31**: it opens with no document
  (`--score` with no file, an empty `/gui_app_open`), its File menu makes, opens
  and closes one, and Close file leaves the window open with the score handed
  back.
  **The multitrack keeps it since 2026-10-30**: it opens with no session
  (`--session` with no file, an empty `/gui_app_open`), its File menu makes,
  opens and closes one, and closing the last leaves the window open.

- ✅ **First native eye pass over X20's actions** (2026-10-21). A copy
  announced "loop off": a completion re-sends the view's loop switch, and
  the host now says the switch only when it moves. Delete/Backspace did
  nothing: the audio editor now removes the span as a cut that copies
  nothing. Preview on/off became one `toggle_preview` switch, "Preview
  edits", ticked while on, and the edit layers moved to Edit. With a dialog
  up and its field unfocused Ctrl+Z undid the file, and in the field it did
  nothing: a dialog now keeps verbs from what is behind it and a field has
  its own history. The key sheet listed `quantize`, `split`, `join` and
  `snap`: a window with readings no longer offers table verbs it does not
  read. Directed host and core tests cover each.

- ✅ **A copy right after a sweep could be refused on a stale reading**
  (2026-10-21, forced in the host harness). The host gated keys on the
  owner's last reading, which may predate the sweep. Readings now mark an
  empty selection (`unselected`), the host reads its own, and a key is never
  refused on that objection alone; regressions mutation-checked.

- ✅ **Audio undo corrected a component absent from the tree**
  *(native clipboard acceptance, 2026-10-18).* After closing a clipboard
  origin, undo restored samples but emitted `/gui_set 1004: no such widget`.
  The simpler reproducer needs no close: the samples view registered its
  optional stacked lane even in a single-view tree, and undo corrected every
  registered id. Both clients now restrict the common view registry to the
  composed tree while retaining reserved component ids across layout changes.
  Regression tests walk undo/redo through single and stacked views.

- ✅ **Closing an audio clipboard origin could free its loaded buffer twice**
  *(found in the native example, 2026-10-18).* The resource service could
  collect a file-owned loaded buffer after its private edited copy was made,
  while close still owned its release. Keep loaded-buffer ownership rooted
  for every open file, including inactive ones, until close; clipboard
  publications retain their separate snapshots.

- ✅ **Concurrent Python editing queries could corrupt FFI responses**
  *(found while validating the audio clipboard, 2026-10-18).* Script queries
  and host callbacks could interleave the size/fill calls on one EditingCore
  handle. Serialize the complete handle call and disposal in the adapter;
  serialize endpoint clipboard-service lookup/publication as well. Keep this
  transport synchronization separate from application operation policy.

- ✅ **Audio focus corrections addressed retired widgets** *(found
  2026-10-18 during the native multi-file review)*. Focus answers were built
  against the previous file's component ids, then delivered after a redraw
  gave the new file different ids. The native host reported `no such widget`,
  and restored cursor/selection corrections could miss their views. Window
  bindings now retain instance-scoped component ids, including across file
  switches, while context versions reject old gestures. Preview corrections
  follow publication; hidden spectrogram lanes receive no cursor correction.
  Both clients test with a real allocator and with two windows on one host.
  The web example's second editor also gets its own canvas; reusing the
  first editor's explicit stage had hidden one window behind the other.

- ✅ **The audio editor's switches are menu entries, not checks** *(the user,
  2026-10-17)*. The preview of the gain envelope is two entries of the Edit
  menu, *Preview on* and *Preview off*, where it is one state; it belongs in
  View as one checked entry, and so do the editor's other view switches. Open:
  the menu needs a checked entry the owner keeps in step with the state, the
  same in the host and in both clients.
  *Closed 2026-11-02, with a test.* Two commits after the entry had already
  done it and left it open: the actions' readings (2026-10-21) give every
  toggle its `checked` and every choice its group, which the host turns into
  a check or a radio wherever the verb appears, and the preview was removed
  from the editor (2026-10-23), so no on/off pair is left. A host test now
  reads the window's menus marked: Files, Spectrogram settings and Loop are
  checks, the views and the body the hand edits radios, and a switch turned
  from a script reads turned.

- ✅ **Cut, Copy, Paste and Paste mix in the audio editor do not agree with
  the selection and the position cursor** *(the user, 2026-10-17)*. A paste
  landed at the start of the selection rather than at the position cursor,
  a cut left the selection standing over other samples, and a paste from the
  menu after a click reached no view, so it worked only with something
  selected. A cut over a long take was refused, the host holding a summary
  of it and no samples. Fixed the same day: a paste lands at the position
  cursor, a cut or a paste clears the selection, a paste with no pointer
  goes to the view the cursor is on, and the audio editor copies on the
  server.

- ✅ **An overlaid gain curve needs its own scale named.** Found in the X14 example capture: unity sits halfway up a zero-to-two curve over a waveform whose ruler measures amplitude. Selecting the curve now states `gain 0..2 (unity 1)` in the pane header; selecting the take restores its caption. The signal ruler continues to measure samples. *(Superseded 2026-10-17: the pane's vertical ruler and read-out are the body in hand's, so the curve in hand is ruled in gain. The same day its range became 0..1, silence to unity: an envelope attenuates and does not boost.)*

- ✅ **A box of notes stretched from the front loses where its notes start**
  *(the user, 2026-10-06, at the first look at a box drawn as its page: with
  the box moved, its notes do not sound as they should -- and then the cause:
  stretched from the front, the box loses the relation to where its notes
  start)*. The document and what plays were right: a trim moves the box's
  edge and its window's start together, and the notes were placed at their
  own seconds. The picture was not. Each box's notes, and its page's anchors,
  were stated **from the box's edge**, and a trim is answered with an
  acknowledgement alone, so the host went on drawing them from the new edge:
  they travelled with it, and the picture stopped being what was heard.
  **Fixed 2026-10-06** by stating a box's notes as a take's samples are
  stated, in **the sequence's own frames**, and drawing them through the
  box's window (its `start`, and `rates`): a trim leaves every note where it
  was played, in the picture the moment the edge moves, and a note that
  starts before the window is not drawn, as it is not heard.

- ✅ **The notes editor's playback does the transport's work** *(found
  2026-09-28, writing `X3.9`'s sound; the user: "A piano roll with MIDI/OSC
  events should run on the server's transport, otherwise we would be
  duplicating functionality")*. `X3.8` stamps every event on the transport's
  clock (`/sched_atTransport`) and plans again from the crate on every play,
  locate and edit, with the client querying the clock first: a second
  implementation of what the transport does for a take, and wrong across a
  loop, since the clock does not wrap. A roll holds concrete data as a clip of
  audio does, so it plays on the server's transport: `PLAN.md`, `T8`, the
  event lane, which the notes editor and the multitrack's notes regions move
  onto. `clausters_editing::notes_playback` is what goes. **Fixed 2026-09-28
  by `T8`**: the playback is an event lane on its transport, an edit is the
  lane's new data (`update`), and nothing asks for the transport's clock.

- ✅ **A roll's edit made every note new** *(the user's log of `edit_notes`,
  2026-09-29: the notes came back with ids #53 to #56, each with a
  `velocity` and an amplitude the author never wrote)*. The crate corrects a
  roll with `notes` and `note_ids`, in a `serde_json` map that sorts its
  keys, so `note_ids` reached the host first and the `notes` behind it
  cleared the ids it had just been given. The next report named every note
  0, as one the hand made, and each gesture rewrote the sequence as new
  events that had lost what the roll cannot draw.
  **Fixed 2026-09-29** in the host's `notes` element: the ids set last are
  kept for a list that arrives after them, applied when the lengths agree and
  consumed there, so a list is named by the ids beside it whichever came
  first.

- ✅ **A roll's OSC markers were sent to the server** *(the same log: "lane
  1001: event 3 was not built: /mark cannot be scheduled in a timed bundle",
  on every edit)*. An OSC event is a message to another application, which
  the server cannot send, and `notes_playback::data` wrote it as a lane
  message. **Fixed 2026-09-29**: a lane's data holds the notes only; the
  lane's own `messages` are commands for the server, and a sequence holds
  none.

- ✅ **Where a pass ends, and the space bar** *(the user, 2026-09-29, trying
  `edit_notes`: the roll should be able to play to the last note's end or
  roll on as the multitrack does, better the second; "For the multitrack the
  same rule as the roll's can be applied for the end of what exists, or an
  end marker can be used"; and "the space bar should be play and stop, so
  that the play head goes back to the position head")*. The notes editor
  marked its sequence's end on every play, the multitrack had a switch, and
  the space bar paused both. **Done 2026-09-29**:
  `clausters_editing::playback::End` -- open (the default), the contents, or
  an end marker -- is how both playbacks say where a pass ends
  (`Playback.end` and `NotesEditor.end` in both clients; core ABI 77), and
  the space bar is play/stop over both windows, a stop going back to the
  position cursor. The end marker is a number from a script; drawing it and
  placing it by hand is open.

- ✅ **A roll navigates only the window it opened on, and a note in hertz
  grows with the zoom** *(the user, 2026-09-29, trying `edit_notes`: the roll
  should scroll to octaves outside its range as the piano widget does, MIDI 0
  to 127 and hertz past MIDI 127, opening on the contents with a margin; and
  "zooming in vertically with the frequency representation should not change
  the boxes' width", since a box's frequency is at the middle of its height
  and nothing says so)*. The crate sent the window fitted to the notes as the
  roll's compass, so nothing past it could be reached; and a note was a
  semitone row high in hertz too. **Fixed 2026-09-29**: the compass is the
  domain's whole range (MIDI 0 to 127; the hertz domain from MIDI note 0 to
  20 kHz) and the fitted window is the slice the view opens on
  (`axes.y.start`/`len`); a wheel over the keyboard scrolls the window, a
  tenth of it a notch, and Ctrl and the wheel zoom it
  (`OnAxis::wheel_pans_y`, the roll's alone). In hertz a note is a bar of a
  fixed height with a line at its centre (`pianoroll::note_height`). Home and
  End place the cursor over a roll and a multitrack too.

- ✅ **A time range over a roll and a multitrack** *(the user, 2026-09-29:
  "The multitrack and the roll need the ability to mark a time range, as in
  the audio editor", with a modifier since the plain drag selects notes and
  boxes, and anywhere on the view; Alt chosen, an Alt click still toggling,
  and the range played as the audio editor plays one)*. **Done 2026-09-29**:
  the host's `range` gesture step sweeps the time range alone and hands a
  press that never moved to the element as a click; a roll and a multitrack
  give it Alt. The range is kept by the editor (beats for a roll, seconds for
  a multitrack) and the space bar plays it as the audio editor does -- from
  its start to its end, back to the position cursor, and the loop switch `L`
  over it or over everything (`play_pass` on both playbacks,
  `clausters_editing_playback_play_pass`; `play(range=, looping=)` in both
  clients). The standalone host plays the same, and learns from the engine
  when a pass stopped on its end mark.

- ✅ **Two windows of one role over one structure draw on one widget**
  *(found 2026-09-28, extending `edit_notes` with a roll in hertz beside the
  one in MIDI notes: "gui_def: widget id 1000 already in use, skipping")*. A
  view names its widgets by `(structure, role, key)` in the core's registry
  (`Application.id_for`), deliberately without the drawer, so that two views
  of one thing agree about which widget draws which part of it. Two editors
  opened over the same structure -- `edit(seq)` twice, which the history
  supports, one pile per context -- then ask for the same id, and the host
  skips the second window's widget. The hertz roll is keyed by its axis, so
  the pair in `edit_notes` works; two rolls in one axis still collide, and so
  would any editor opened twice over one structure, since every view names
  its widgets through that one door. Open: whether the window belongs in the name,
  or a second editor over a structure is refused and hands back the first.
  **Decided 2026-10-06, by the user**: the first is handed back.
  **Fixed 2026-10-06**: `edit` over a structure with an editor of its kind
  open on it -- for a roll, over the same axis, so a roll in hertz beside one
  in MIDI notes is still two windows -- answers that editor and opens nothing,
  found among the views of the structure's editing context, in both clients.
  A closed editor is not handed back, and a timeline is rendered into a new
  sequence by each call, so it never finds one.

- ✅ **The roll has no play cursor, and its ruler places nothing** *(the
  user, 2026-09-28, trying `X3.9`: "The roll has no play cursor or it does
  not work, it cannot be positioned, there is no cursor advancing with
  time")*. `X3.7` and `X3.8` gave the notes editor a window and a playback
  and never joined the two: the roll's axis anchored no playhead, the editor
  asked the host for no clock, and a click on the ruler reached the crate as
  a tag it did not read, so no cursor was kept and a play always started
  from the top. The audio editor had all three. **Fixed 2026-09-28**: the
  roll anchors its playhead at 0 and the editor asks for the notes
  transport's position when it opens (both clients, and the standalone
  host's roll window); the ruler's `locate` is the outcome's `locate`, a
  beat of the sequence, which the editor keeps as its cursor and cues a
  stopped transport on (`NotesPlayback::cue`). The standalone host's roll
  also plays now -- the space bar, a cue, an edit heard from either window
  -- where before it drew and edited only.

- ✅ **The play cursor of a take at another rate than the engine's runs
  ahead** *(found building X7, 2026-09-24)*. The audio editor's playback
  converts every frame to the engine's samples and the reader scales its
  phase, so the take is heard at its pitch and ends where it ends; the play
  cursor is drawn from the transport's position read as frames of the take,
  so over a 44.1 kHz take in a 48 kHz session it runs ahead by the ratio. The
  view has to scale the position by its rate over the engine's.
  **Fixed 2026-09-25**: `Host::head_clocks` — the one place a playhead's
  reading is resolved, for both fronts and whoever plays — reads a transport
  on a view that declares its samples' rate as that view's own frames, the
  position times its rate over the engine's. The device clock is left alone,
  since an anchor on it is in the engine's samples. The reading is rounded to a
  whole frame: a locate sends the frame as the nearest engine sample, and
  scaled back unrounded it stood a fraction of a frame beside the position
  cursor at a zoom that draws samples.

- ✅ **A looping selection does not follow a new selection** *(the user,
  2026-09-25)*. Redrawing the selection while it loops leaves the loop on
  the old span. It was never otherwise in the audio editor opened from a
  client: the live follow (`transport_follows_selection`) is the host
  monitor's, and it acts only in a host that owns the transport -- a
  standalone session (`bin/clausters-gui.rs`) -- while the editor's
  `selection` arm, before X7 and after it, keeps the span for the next play
  and tells the playback nothing. It has to answer a new selection, while a
  loop plays, with the playback's `set_loop`, bound for both clients; and
  in a window that plays itself the host's sweep should not touch the
  monitor's loop.
  *(Fixed 2026-10-07. The editor answers a `selection` with the span a loop
  would repeat over -- the selection, or the take with none, as `space`
  says -- and the `locate` a sweep is let go with, which lands on the
  selection's start, with the same span and `place`; both clients hand it
  to the playback's `follow` verb, which moves the loop from where the
  transport stands and, with `place`, locates the head on the span's first
  frame. That placing is not in the entry above and is why `set_loop` alone
  was not enough: a transport past its loop's end runs on and never wraps,
  so a span drawn behind the head would have left the take playing on
  outside it. The playback acts only for the file in focus, rolling, on a
  pass that loops, which it now remembers from its last `play` or `pass`;
  a pass that runs to its end keeps the end it was played with. In the
  host, `transport_follows_selection` stays out of a window whose owner
  plays it. The start is matched within what single precision keeps of a
  frame: `crates/clausters-gui/PLAN.md`, "A selection is reported in single
  precision".)*

- ✅ **A roll over a rendering was offered the drag it could not keep**
  *(found 2026-09-27, writing the notes editor's window over the catalogue's
  roll)*. `catalogue::pianoroll` marked a roll that cannot be edited with
  `notes_editable: false`, which is the **clip's** prop for the notes layer
  inside a box; the `notes` element standing on its own reads `editable`, and
  read nothing, so a roll over what a generator produced offered every drag
  and the owner unwound it after. Fixed the same day: the catalogue writes
  `editable`.

- ✅ **Each editor writes the conversation's turn again** *(audit 2026-09-25,
  with the server's)*. `audio/editor.rs::event` and `multitrack/editor.rs::event`
  build the same conversation `Message` from the event and map
  `Turn::{Nothing, Closed, Step, Stale, Route}` onto an `Outcome` with
  `conversation::answer`, differing only in who owns a widget, the resync and
  the route. The score editor would be a third copy: one
  `conversation::turn(event, version, window, owns, route, resync)`.

  **Fixed 2026-09-27, before the notes editor would have been the third copy
  (`X3.4`).** `turn::turn` reads the message and answers every turn but the
  gesture, which it hands to the editor through the `Converse` trait: the
  conversation, the window, who owns a widget, the resync, the route, and a
  window verb answered before the conversation (the audio editor's save and
  play). `turn::Turned` fills the fields every outcome shares. Both editors
  are the one call now.

- ✅ **A roll's edit sends every note at its velocity's amplitude** *(found
  2026-09-27 by the user, by ear, in `editors/edit_notes` with its timeline
  looping: after one drag the whole melody came back much louder and the high
  note saturated the speakers)*. The server's own log (`RUST_LOG=clausters::osc=trace`)
  settles what reached it: before the edit every note arrived with the
  author's `amp` (0.1, and 0.4 on the last one); after it, **every** note --
  not only the one that was moved -- arrived as `amp 0.78740156`, `velocity 100`,
  which is 100/127, about +18 dB. Nothing was duplicated: one `/synth_new` and
  one `gate 0` per note, from one pass.

  So the write-back rebuilt every note from what the roll can say (start,
  length, pitch, velocity, channel) and the amplitude the author wrote was
  replaced by the roll's velocity. Where exactly is not pinned down: an offline
  replay of `NotesDomain.project` with a hand-built `notes` payload, before and
  after the timeline had played, kept every `amp`, so the difference is in what
  the live host reports, in the crate's `events` reading of it, or in how an
  `Event` turns a `velocity` into an `amp` -- one of the three seams this
  milestone exists to settle. It is left for `X3` on purpose: patching today's
  `NotesDomain`/`NotesEditor` would be work on the part it replaces.

  **What it blocks:** `C54`'s by-ear acceptance over `editors/edit_notes`
  (`clients/python/PLAN.md`), since any edit in that window changes the level of
  what the pass plays. The pass itself was checked without the roll -- edits
  from another thread, and the server's output recorded.

  **Fixed 2026-09-27, in the host.** The document's catalogue holds a roll's
  quintuples as `Vec<f64>` and serializes the velocity as `12.0`; the host read
  it with `as_i64()`, which refuses a float, and fell to its default of 100 --
  on every note, and the channel to 0 the same way. So the roll drew every note
  at 100 and the first drag reported 100 for all of them, and the crate's
  intake, seeing each velocity differ from the one it projected (0.1 * 127 ->
  12), wrote `velocity 100` and its amplitude onto every note. The host now
  reads both as numbers and rounds them; the intake was right, and compares the
  integer it projected with the integer that comes back, so an untouched note
  keeps the amplitude its author wrote.

- ✅ **The graphs a note plays in are never freed** *(found 2026-09-30,
  writing `X3.11c`)*. A channel's graph and each note graph are named by what
  they hold (`clausters_core::event_graph`), so every new shape -- a curve
  added, a note started with another control -- is a new def sent to the
  server, and none is ever freed: they accumulate for as long as the server
  runs, and on a server with a data directory they are persisted, so they
  outlive it. What is missing is giving a def back once no instance and no
  channel graph names it (`/def_free`), and deciding whether generated defs
  are persisted at all. **Related:** "A GraphDef carries the buffers it
  plays" (`crates/clausters-server/PLAN.md`, Future directions): if a def keeps its buffers,
  persisting one persists them too. **Decided and fixed 2026-10-01** with the
  user: generated defs are **not persisted**, and whoever generates one frees
  it. Every generated name begins with `tmp_`, the server's existing mark of a
  def it never writes (`tmp_ev.` for the curves' readers and graphs,
  `tmp_mt.` for the mixer); a note or channel graph is named for the lane it
  plays from (`CurvePlan::scoped`, the lane's node id), so two playbacks on
  one server never share one; and `NoteCurves` frees, with `/def_free`, every
  graph no instance still alive plays, on each pass and at teardown. The four
  readers and the mixer's defs are a bounded set every playback shares, and
  are only kept out of the store.

- ✅ **A curve added while a sequence plays cuts its channel** *(found
  2026-09-30, writing `X3.11c`)*. A slot's members are fixed by its def, so a
  channel whose set of shapes or of curves changes is a new graph, and its
  instance is made again: the notes sounding in the old one stop at once,
  releases included. An edit of a curve's points does not do this -- a table
  is replaced under its reader -- only one that changes which curves there
  are. Keeping the old instance until its notes end, and adding the new one
  beside it, would make the change as seamless as a point dragged. **Fixed
  2026-09-30** that way: `NoteCurves` makes the new instance under the
  channel's next generation and keeps the old one -- its notes' releases are
  the lane's, sent to their own nodes -- with every table it may read, until
  the next pass gives both back; a channel whose last curve goes finishes its
  notes the same way.

- ✅ **A note cannot be written into the second voice** *(found 2026-10-05,
  building `X5.5.2`'s voice tool)*. The page's `insert` gesture names the
  item the new note **follows**, and an insertion after an item goes into
  that item's voice and adds its time to it, so there is no press that writes
  a second line against music already there. The voice tool is therefore the
  **selection's**: it shows the voice of what is selected and moves it
  (`voice`), which is how two lines written as one come apart, and it is not
  an input state. Writing into a voice directly needs the gesture to name a
  **moment** on the staff -- the measure and the onset the press fell at --
  and an operation that writes there without moving what the other voice
  holds. *(2026-10-05: that is the edit cursor of "Writing notes has no
  cursor, and a note written pushes the rest along", below -- a place in a
  voice, and an entry that replaces there. This closes with it.)*
  **Fixed 2026-10-05 with note entry**: `Ctrl+Alt+2` puts the edit cursor in
  the second voice, and what is entered there is written against the first,
  which does not move; the voice is made, and padded with a rest to where the
  entry starts. The bars past a second voice's end are left empty rather than
  given a rest each (`<mSpace/>`), which is what the page drew the first time
  one was written.

- ✅ **The value and dot tools do not act on the selection** *(found
  2026-10-05, the same step)*. They are the input state alone: with notes
  selected, picking an eighth changes what the next press writes and leaves
  the selection as it was, where the accidental tool, beside them, is the
  selection's when there is one. One rule for the three, or the difference
  said in the tool's tip, is to be decided with the palettes (`X5.6`).
  **Decided 2026-10-05 with `X5.6`**: the toolbar is what a hand writes with
  and the palettes are what is done to what is written. The value, the dot
  and the rest stay the input state, as their tips say; a selection's values
  change by `scale` (Notes, Longer and Shorter), and its accidentals by the
  Accidentals palette, which always acts on the selection. The accidental
  *tool* keeps both readings, since arming one for the next note is its
  reason to be on the toolbar.

- ✅ **A text of the page cannot be edited where it is drawn** *(found
  2026-10-05, closing `X5.5.4`)*. A press on a title selects it and the status
  line says its field and its place; changing it is the page text dialog, or
  `set_text`. Editing it in place needs two things the page does not do: to
  report a **double click** on an element, as against the press that selects
  it, and to hold a text field over the box the text is drawn in, which moves
  with the scroll and the zoom. Both are the host's `score` element's, and the
  field's commit is then the `text` verb that exists.
  **Fixed 2026-10-05**, without the field: the state is the page's own. A
  double click on a text of an `editable` page takes it up, all of it
  selected; the page draws the string as it stands, with its caret and what
  is selected, at the text's own anchor -- so it moves with the scroll and
  the zoom because it is the page drawing it; the keys are a field's (the
  one function both now call); Enter writes it, Escape leaves it, and so does
  going elsewhere -- a press on the page, or the focus leaving it, which the
  host now tells an element (`Element::blur`). What is reported is
  `"text" <id> <string>`, and the editor reads it as the `text` verb. A page
  that edits takes the keyboard focus for this, and says nothing about it.

- ✅ **The dialogs' labels and the toolbar are not laid out by eye yet**
  *(the same day)*. The widths of a form's captions and fields, the height of
  the footnotes' field, and the size an outline glyph is drawn at were set by
  reasoning, with the window not on screen; they are to be judged in the eye
  pass that closed `X5`.
  **Done 2026-10-05**, looking at the window in a browser at the user's
  display factor (1.33), with a system face and with the built-in one. A
  form's captions are 170 wide (the longest, "Bottom margin (mm)", was cut at
  150), its fields 340, its rows carry no margin of their own -- the pitch
  went from 50 to 28 -- and the footnotes' field holds four lines. The
  toolbar's symbols are drawn at `tools::SYMBOL_SIZE` and the palettes' at
  `palettes::SYMBOL_SIZE`; see the entry on the symbols, below.

- ✅ **Two lines of the page's head run into each other** *(found
  2026-10-05, the first look at the page)*. In the example the subtitle,
  centred under the title, and the composer, right-aligned on nearly the
  same line, overlap where the one ends and the other begins. Not yet read
  in the code; the first thing to check is whether the cells were sized with
  the engraver's text metrics while the host draws the text in its own,
  wider, face.
  **Fixed 2026-10-05**, and it was not the face's width: the host took the
  font size the engraver names -- the em -- for the height of its own line of
  capitals, so every text of a page was drawn at 1.4 times the size the
  engraver had laid it out for, and two cells it had kept apart ran together.
  The page's text is drawn at 0.7 of the em now
  (`graphics::score::CAP_PER_EM`), and its hit box is as wide as the string
  is in the host's face.

- ✅ **The symbols of the toolbar and the palettes cannot be read** *(the
  same look, and the user's own: "it is not clear what each glyph is")*.
  Four things, in the toolbar and the palettes alike:
  - **They are drawn too small.** An outline is drawn in the body text's
    cell, which is right for a letter and small for an articulation dot, an
    accent or an accidental.
  - **At that size they deform.** The toolbar's sharp is missing one of its
    lines: a stroke thinner than a pixel is lost, or two fall on one. An
    outline wants a size at which its thinnest stroke is a pixel, and
    placement on the pixel grid.
  - **Some are text where a symbol exists.** The two grace notes of Notes
    show their name cut to a letter and an ellipsis, in a cell one glyph
    wide: the engraver handed no outline for their codepoint, so the label is
    the fallback. The slur and the tie of Lines, and the toolbar's tie, are
    words as well.
  - **Some have no symbol at all**: the barlines of Measures, and the voice.
  **Fixed 2026-10-05**, each of the four:
  - *Size.* A symbol's size is its text's, so a tool that shows one sets
    `text_size`: 2.5 on the toolbar (an em of 22 logical pixels) and 3.5 in
    the palettes (30). What made them look small was as much the words: the
    host's default text was capitals as high as the whole line, half again a
    desktop's own text. It is three quarters of the line now, for every
    window (`crates/clausters-gui/PLAN.md`, "Found by use").
  - *Deformation.* The host keeps a stroke a pixel wide: under the size where
    a music font's uprights are a pixel it draws the outline's edges over the
    fill. And an outline steps by its own width, so a dynamic of two letters
    is not run into its neighbour or cut to nothing.
  - *Words.* `score::icons` draws what the engraver's face does not hold,
    and completes the table the window carries: the grace notes (the face's
    eighth, smaller, with its stroke), the slur, the tie, the hairpins.
  - *No symbol.* The same module: the barlines and the repeats (under SMuFL's
    own codepoints, so a face that has them wins), the voice, the measures'
    three verbs, the breaks, "none", and the transport's back-to-start --
    these under codepoints of the editor's own, in a private plane.
  The palettes' column scrolls, which showed up as soon as the symbols had a
  size: its last groups were under the window's foot.
  Left as they are: the voice selector and the layout selector of the
  toolbar are words (`v1`, `v2`; `page`, `line`) -- symbols since
  2026-10-06, the entry below.

- ✅ **An edit to a sounding pitch does not rewrite the written one** *(found
  2026-10-05, closing `X5.7`)*. The pitch family is coherent -- moving a note's
  `midinote` in a roll rewrites the `freq` and the `degree` it holds -- and
  `pitches` is outside it: an event that holds both keeps the written pitch it
  had after the note was dragged, so the page and the sound part ways. The
  family's rule would be to respell `pitches` by `spelling` when a sounding key
  is set, and to set `midinote` when `pitches` is. It waits on the way back
  from the roll to the score ("From the roll to the score"), which is what
  reads a sequence edited as numbers.
  **Fixed 2026-10-06**, by the family's rule alone: setting a sounding key
  on an event that holds `pitches` spells them again by `spelling` (by whole
  octaves they keep their letters and a forced sign), and setting `pitches`
  on an event that states a sounding pitch moves its `midinote`. What a
  sequence edited in the roll means to the score that rendered it is still
  "From the roll to the score".

- ✅ **The score's page was in no window** *(found 2026-10-05, the user's
  first look at `notation/score_editor`: "It is not shown, and the score can
  be neither created nor opened")*. The crate wrote the container the page
  sits in as `"type": "scroll"`, a name the wire dropped when it took the
  model's (`plane`). The host builds a type it does not know as nothing and
  a leaf carries no children, so the page was never placed -- while every
  message to its id was still answered by the editor, which is why the
  host's tests (they deliver to the id) and both clients' (they read the
  tree) all passed. Fixed by the name, and pinned where the two meet: the
  host's test of the window it opens now refuses a tree with an unknown type
  in it and asks that the page be found in the window.

- ✅ **A written system break was laid out as if it were not there** *(the
  same look)*. The page view asked the engraver for `breaks: auto`, on a note
  saying it had been measured to honour a written break; it does not --
  the example's break before the fifth of eight bars was drawn before the
  seventh. `smart` honours one only on a system at least `breaksSmartSb`
  full (two thirds by default: a break after one bar of four is ignored), so
  the page view is `smart` with that threshold at zero, pinned against the
  engraver in `clausters-notation`.

- ✅ **A written page break does not turn the page** *(the same day, measured
  while fixing the entry above)*. The engraver's system cast-off reads `sb`
  and has no visit for `pb`: under `auto` and `smart` a page break is neither
  a new page nor a new system, and only `encoded` honours it -- the mode that
  breaks nowhere else. So Measures, Break, Page writes a `pb` the page view
  does not show. Either the engraver is taught it (a `VisitPb` beside
  `VisitSb`, carried as a patch of the vendored build) or the break is
  written as something the cast-off does read. **Decided 2026-10-05, by the
  user: the engraver is not patched** -- reading `pb` only when the encoding
  is followed whole is its design, not a defect. The page view honours the
  break on its own side of the engraver (for instance by casting off the
  stretch between two page breaks as its own run of pages); which way is
  settled when it is taken.
  **Fixed 2026-10-05, that way**: a score with page breaks is written as one
  document per run (`notation::sheet_to_mei_pages`), each engraved on its own,
  and the page view stacks their pages, numbered as the whole score's
  (`docs/decisions.md`, "A page break is honoured by laying the score out
  twice"). Checked in the browser: a break before the third bar of the example
  leaves two on the first page and opens the second, numbered 2, with the
  third. **Left open**: a slur or a hairpin that crosses a page break is drawn
  in neither run.
  **Fixed 2026-10-06**: a line across a page break is written once in each
  run it is in -- to the end of the run it starts in, through one it passes,
  from the start of the one it ends in -- each end a beat of the run's own
  measure, which the engraver matches and draws open at the edge as it does
  across a system break. A slur, a hairpin, a phrase mark, a bracket and an
  octave line are; pinned against the engraver. Still open: a glissando and a
  beam across a barline, which are lines between two notes and have no end a
  page could stand in for.

- ✅ **The example's page had no play cursor** *(the same look: "The play
  cursor cannot be seen either")*. Two causes. The example opened the editor
  on the ambient host, which stands alone: the cursor is the position of the
  score's transport, and only a host that is a client of the server reads
  one. The page had `session.gui()` and the script did not; closing `X5.9`
  the pair was made alike by taking the call out of the page, the wrong way
  round. Both have it now, as the notes editor's examples do, and the books
  say which host draws a cursor. And the line itself ran from the title into
  the next system: the room it takes past a system was 0.6 of the *system's*
  height, a staff's stem room on one staff and three times it on a grand
  staff; it is a measure of the staff now (`notation::cursors::stem_room`).

- ✅ **Writing notes has no cursor, and a note written pushes the rest along**
  *(found 2026-10-05, the user's first sitting at the page: "There has to be
  an edit cursor ... The pitches entered cannot displace the others, neither
  within the bar nor across bars")*. Today a press on empty staff, with
  `entry` on, calls `notation::edit::insert`, whose own doc says what is wrong
  with it here: "everything after it moves later by its value". So a note
  written into finished music shifts every note after it in the bar and
  re-bars the ones after that; the place it goes is wherever the pointer fell,
  after the nearest item; and the same press selects and drags when it lands
  on a note, so writing and moving are one gesture told apart by a pixel. What
  it is to be is the settled principle of notation programs:
  - **Note entry is a mode with a cursor.** Entering it puts an **edit
    cursor** on a staff, at a time and in a voice, drawn on the page; pitches
    are entered *at the cursor*, and outside the mode nothing is written.
    The cursor is a second line beside the play cursor, and is the host's
    `score` element's to draw from a place the editor names.
  - **An entry replaces; it never adds time.** A pitch entered over a
    **rest** makes a note of the value in hand there, and what is left of the
    rest stays a rest. Nothing after the cursor moves, in the bar or across
    bars: the bars keep their length and every other note its time.
  - **A pitch entered where a note already is joins it as a chord**, rather
    than replacing it or pushing it.
  - **Outside the mode a press selects and a drag moves**, as now; inside
    it a press is an entry and never a drag.

  **Decided 2026-10-05**, by the user, before it is taken:
  - **A value longer than what is left of the bar goes on into the next
    one**: it replaces the positions it reaches there, and the two parts are
    joined by a tie. The bar never grows.
  - **A chord is built two ways**: a press on another line or space where
    the note is, or a pitch entered from the keyboard with a modifier key
    held.
  - **Pitches are entered from the keyboard too, and the keyboard moves the
    cursor.**
  - **The window opens outside the mode.**
  - **The mode is entered with a key or with a button of the toolbar.**
  - **The cursor is put where the selection is**: entering the mode with a
    note or a rest selected puts it on that note or rest, and with a staff
    selected at the staff's start.
  - **The cursor goes when the mode is left, and playing leaves the mode**:
    a play switches note entry off, and the cursor goes with it.
  - **`insert` stays, as its own verb, and it moves everything after it.**
    It is for measures above all (inserting bars) and may serve for notes;
    it is never what an entry does.
  - **The cursor is how the second voice is written**: it stands in a voice,
    and an entry replaces in that voice alone -- which closes "A note cannot
    be written into the second voice", above, when this is built.

  **Decided later the same day**, by the user:
  - **With nothing selected, the cursor goes where it was last left**, and
    to the first beat of the score when it has not been anywhere yet.
  - **The pitches are the letters `a` to `g`.**
  - **The cursor advances by the value after each entry**, and the arrows
    take it back or on.
  - **`N` switches the mode on and off, and `Escape` switches it off**, as
    is the convention (the toolbar's button beside them).
  - **Every key of note entry is a binding**, set by file like the rest of
    the host's key table (`[gui.keys]`, `--keys`), never spelled in an
    element.

  **The default keys, agreed the same day** (each a binding like the rest):
  - **`Shift` + a pitch letter adds that pitch to the chord** at the cursor,
    which then does not advance.
  - **`Left`/`Right` move a note or rest at a time, `Ctrl` + `Left`/`Right`
    a bar at a time, `Alt` + `Up`/`Down` to the staff above or below.**
  - **`Up`/`Down` move the note just entered a step, `Ctrl` + `Up`/`Down` an
    octave**; they do not move the cursor.
  - **`Ctrl` + `Alt` + `1` to `4` move the cursor to that voice.**
  - **The digits pick the value in hand.**
  - **A letter writes its pitch in the octave nearest the note before it.**

  Still to settle when it is taken: the letters are bindings already (`E` is
  `split` in the host's table), and inside the mode its keys go first, so
  the table grows a binding scoped to a mode rather than a second name for
  `E`. What it
  touches: the model gains the verb an entry is (a write over a stretch of a
  voice, where `insert` adds time), bound in both clients; the host's `score`
  element draws the cursor and reads a press by the mode; the example's
  prose and both books' paragraph on a gesture change with it.
  **Built 2026-10-05**, as decided. The model's verb is `enter`
  (`notation::edit::enter`, `Op::Enter`, in both clients): a stretch of one
  voice written over, at a time or at the time an item starts, or a pitch
  added to the chord there. The crate's `score::entry` keeps the cursor's
  arithmetic, and the editor the mode, the cursor, where it was left and the
  note just written. The host's `score` element reads a plain press on a staff
  in the mode as `"enter" <column> <position> <staff>` -- the element whose
  column it fell in -- and draws the cursor the editor names (`edit_cursor`);
  the key table grew **scopes** (`[gui.keys.score]`, `[gui.keys.note_entry]`, a
  window's `keys`), read first in a window that names them, so the letters are
  pitches in the mode and `E` is still `split` elsewhere. The toolbar has the
  pencil, the menu's entry is Note entry, and the window opens outside the
  mode. Checked in the browser: entering, chords by key and by press, the
  second voice, the arrows, Escape. Left as found: overwriting the note a slur
  or a hairpin starts on takes the spanner with it, as a deleted note does.

- ✅ **The ○ entries are notation the model does not hold** *(listed by
  `X5.6`; taken 2026-10-05)*. Each is the model growing an item or a field,
  with its emission, its reading, its `Op` and its palette entry.
  **Decided 2026-10-05, by the user: notation and sound** -- what an entry
  means to a performance is the render's as well: a tempo mark sets the
  tempo, the pedal is controller 64, an octave line moves the sounding
  pitch, a tremolo is its repeated notes, an arpeggio staggers its chord, a
  glissando is a curve, and repeats and endings are played out.
  **Built 2026-10-05**, every ○ entry of the list above: the model's marks
  (a tremolo, a roll, a breath or a caesura, let it ring, a beat repeat, a
  fingering, a chord symbol, lyrics), its spanners (a phrase mark, a
  glissando, the pedal, the four octave lines, a bracket, a beam across a
  barline, two notes alternating), what is written at a point (`Control`: a
  tempo mark, a direction, a rehearsal mark), the grid's changes of key,
  endings, navigation marks, measure repeats and numbered rests, a staff's
  changes of clef, lines, names and transposition, and the groups of staves
  -- each written and read through the engraver's own document, a verb of the
  palettes (three new groups: Text, Repeats and jumps, Keys and clefs, and
  Staves), a method in both clients and an operation in both shells. The
  interpreter plays them (`notation::performance`), the render carries the
  tempo map, the pedal lane and a glissando's bend, and the page's cursor is
  drawn over the same reading (`docs/decisions.md`, "What a page writes is
  what it plays"). Checked in the browser, each drawn as the engraver draws
  it. **Left open**: the sound, which nobody has listened to; let it ring
  drawn under nothing visible on a note with a caesura; a slur or a hairpin
  into a measure that becomes a repeat is dropped with the items the repeat
  replaces.
  **Fixed 2026-10-06, the last**: what is written at an item of a measure
  drawn as a repeat -- a line's end, the pedal, a tempo, a direction, a
  rehearsal mark -- is written at its beat of that measure, the sign standing
  where the item's element would be, and read back onto the item the measure
  holds there. Pinned in the model and against the engraver.
  **Fixed 2026-10-06, let it ring**: the caesura was where it was seen and
  not the cause. The tie was written to the next item, and the engraver
  draws one only when it ends inside its own measure and starts on a note:
  so it drew none on the last note of a measure -- where a caesura stands --
  none on the last note of a voice, and none on a chord. It is now written
  as what it is (the user, the same day: "a tie that leaves the notehead and
  goes nowhere; a rest after the note is the common case"; "one never
  arrives at a note"): from each notehead of the item's last written part
  to a beat of that measure -- a beat on, or half the way to the next note
  or the barline where either is nearer. Pinned against the engraver.

- ✅ **A channel group is not edited as one** *(`X5.8.1`: "editing a group
  as one is not built")*. The render writes a staff's dynamics as the same
  lane on each channel of its group, each naming the group in its target;
  an edit to one of them in the roll changes that channel alone.
  **Fixed 2026-10-06**: the sequence's edit to a lane gives every other lane
  of its group -- the same target but for the channel -- the edited lane's
  points, and removing one removes the group.

- ✅ **New and Close are in the File menu and do nothing** *(`X5.8.2`)*.
  **Decided 2026-10-05, by the user**: New replaces the score in the same
  window, as Open does and as one entry of the history -- one staff, treble
  clef, common time, C major, four empty bars; Close closes the window, and
  with changes not saved asks first: save, do not save, or cancel.
  **Fixed 2026-10-06**: both are the File menu's. What its file holds is the
  document the editor last opened, saved or made new, so an undo back to it
  is nothing to save; a holder that wrote the file a save named says so
  (`saved`). Close with something to lose opens a form -- Don't save,
  Cancel, Save -- and a Save with no file asks for one first; the turn names
  the close (`close`), and its holder closes the window once the file is
  written. An Open now makes the file it read the score's. The window's own
  close mark still closes without asking.

- ✅ **The host's `L` and the toolbar's loop are two switches** *(left
  open by `X5.8.3`: "a press of `L` after the toolbar turned it may ask for
  the state it already has")*. The editor's switch was the one a play read
  and the host's the one `L` turned, and nothing told the host when the
  toolbar or the menu turned the editor's.
  **Decided 2026-10-06, by the user**: a set of measures or of notes is
  selected and a play loops it -- "the same behaviour as the other editors,
  in another domain, the notation's".
  **Fixed 2026-10-06**: a turn of the toolbar's switch or of the menu's
  carries `looping` on the window, which is the host's own switch, so the
  three are one and `L` starts from where it stands. And a selection is **a
  stretch or a place**, as a swept range and the position cursor are in the
  other editors: a measure pressed on its staff, a selection extended with
  Shift, everything, or several items picked, is the stretch a play plays
  once and a loop repeats -- from its first note to the end of the one that
  ends last, though the measure holds one note; one item picked is where a
  pass starts.

- ✅ **A window's widgets asked one by one engrave the score once each**
  *(found 2026-10-06, looking at a selection in the browser)*. A client asks
  the editor for a window's widgets one at a time (the door's `props`), and
  the score editor answered each with the whole window corrected -- the page
  engraved again -- whichever widget was asked for. Measured in a page: one
  `select` made from the script engraved the score 165 times, once for every
  tool and palette entry, three loads each with a page break written. A
  press on the page does not take that path, so a hand never saw it.
  **Fixed 2026-10-06**: only the page and its scroll are answered with an
  engraving; the status line is answered with its sentence, a tool with the
  chrome's state. Pinned by counting what the engraver draws.

- ✅ **A run of pages after the first carries the engraver's own credit**
  *(found 2026-10-06, the same look)*. The engraver signs the foot of a
  document's first page where no foot is written, and a run that opens on a
  page break is a document of its own: the score's second page had the
  credit the first one, which has a foot, does not.
  **Fixed 2026-10-06**: a run that does not start the score is written with a
  foot, an empty one where the score has nothing on every page. Pinned
  against the engraver.

- ✅ **The page number stood in the middle of the head** *(the user,
  2026-10-06, looking at a second page: "page numbers do not go at the top in
  the middle")*. The running head wrote it centred, on every page from the
  second.
  **Fixed 2026-10-06**: it stands at the page's outer corner, as a score's
  page numbers do. The head writes it against the right margin, which is the
  outer one of an odd page, and the page view turns an even page's over to
  the left, as far from the paper's left edge as it was from the right --
  where it already writes the number over the engraver's count. Pinned
  against the engraver.

- ✅ **The window's close mark loses unsaved changes without asking**
  *(found 2026-10-06, building Close)*. The File menu's Close asks; the mark
  on the window's frame frees the window at once, since the host closes it
  before any owner hears. Asking there means the host holding a close until
  an owner that wants to ask has answered -- a window prop saying so, and a
  close request the owner confirms -- which is the host's, for every
  editor, and not the score editor's alone.
  **Fixed 2026-10-06**: a window carrying `ask_close` is not closed by its
  close mark, nor by a desktop window's Escape: it reports `close`, as its
  menu bar's entry for it where the bar has one, and its owner frees it once
  nothing is left to lose. A second close the owner has answered nothing
  since closes it anyway, so an owner that stopped answering cannot keep it
  open; and a standalone host whose owner freed its last window ends, as the
  close mark ends it. The score editor's window asks when it has its forms
  to ask in; a bare one closes at once, since the score it edits is the one
  its holder keeps. *(Narrowed the same day, by the user: a window asks only
  where it is the work's one holder -- the entry after next.)*

- ✅ **The standalone session's windows close without asking** *(found
  2026-10-06, after the entry above)*. A window asks only where it is the
  work's one holder, which is a standalone host's, and there only the score
  editor's asked: the multitrack and the rolls edit the session the host
  saves with Ctrl+S, and their windows closed and let unsaved changes go.
  This entry first said it waited for the chrome in standalone; it did not,
  since the close form is a dialog any window holds on a page of its own,
  with no menu bar or toolbar around it. And a roll is not a holder of its
  own: the user, the same day, on an application inside another -- the outer
  one governs, the multitrack here, and when its window closes every window
  that depends on it closes too (`crates/clausters-document/PLAN.md`, "An
  application inside another").
  **Fixed 2026-10-06**: the session knows whether it has changes its file
  does not hold (its history's version against the one last written or
  opened); the multitrack's window holds the close form the closing module
  builds (`closing::stack`), numbered by the host, and says `ask_close`; its
  editor answers the rule like every editor, and the form's Save writes the
  session and closes -- a save that fails says why on the status bar and
  keeps the window. A roll opened from the multitrack depends on its window
  (`Host::depend`), so the multitrack's window takes its rolls with it
  whichever way it closes, and closing a roll alone loses nothing.

- ✅ **Closing and the key sheet are every application's** *(asked for by
  the user 2026-10-06: F1 and the close are a general mechanism, and have
  to be available equally to any application; F1 works with no chrome; and,
  decided the same day, an editor a client holds does not ask at all --
  "the client can close it, and it already has the data in the handle, which
  can open the window again; what matters is that the edited information is
  not lost, and if it is already in the client's objects it is not, and the
  client is responsible")*. The host half was general already; the
  application half was the score editor's alone. **Done 2026-10-06**:
  - **The close is one rule** (`closing`): at once, unless the window is the
    work's one holder and has something to lose, and then the editor's form
    asks. The shared turn reads the window's `close` for every editor; an
    application adds whether it has something to lose, whether its holder
    said the window is the only one (`asksToClose`, which the standalone host
    says and no client), and the form it asks in, which the module builds;
    every editor's outcome carries `close`; both clients' `Editor` and the
    standalone host free the window on any editor's. So a client's score
    editor, whole or bare, closes at once by its mark and by File, Close, and
    the standalone host's asks.
  - **A scope is the application's** (`score::keys`): the window brings its
    scopes, their default chords and the words F1 shows them with (its
    `verbs` prop, bare or whole), and the host lays them into its table under
    what the user bound -- three layers, so a config's
    `[gui.keys.note_entry]` still wins whenever the window opens. The host's
    table names no application now.

- ✅ **The standalone host's score neither plays nor exports**
  *(`X5.8.3`, `X5.8.4`)*. **Decided 2026-10-05, by the user**: with
  `--score` the host boots its embedded server, as `--session` does, and
  plays the score with a simple def of its own; it exports with the MIDI
  writer the clients use.
  **Fixed 2026-10-06**: `--score`, in a build with `standalone`, opens the
  on-demand server and a player as `--session` does. The score's render
  plays as a roll's sequence plays in that host -- the editor's playback on
  a transport of its own, through the player -- and the page's cursor is
  bound to that transport, as a client's score editor binds it; a pass, a
  stop, the loop switch, a rewind and an edit heard on are the turn's, as
  in both clients. The def is the server's built-in `default`, which a
  render's events name by naming none. An export writes the render with
  `clausters-midi`, the clients' writer, which the `score` feature now
  pulls in. Nobody has listened to it.

- ✅ **The toolbar's voice and layout selectors are words** *(the symbols'
  entry, above: `v1`, `v2`; `page`, `line`)*. They take symbols, as every
  other tool has.
  **Fixed 2026-10-06**: the voices are the quarter with its stem up and
  with it down, as a page tells two voices apart -- SMuFL's two, the second
  drawn from the face's first turned over where the face lacks it -- and
  the layout is a sheet with its systems and a system running on, both the
  editor's own. Found with them, by eye: **the latches read as on when
  off.** A toggle drawn as a button took, off, the fill a segmented
  choice's chosen option has, so the toolbar's note entry, dot, rest and
  loop all looked pressed; the host now draws a latch as an option chosen
  or not -- the field's well off, the chosen fill on.

- ✅ **A glissando's pitch, and how it is heard** *(the user, 2026-10-06,
  in the score editor: a glissando must be logarithmic in frequency to sound
  right, or go through midi-to-hertz, depending on how it is built)*.
  Checked, and it already is: a glissando (MEI's `gliss`) renders as the
  note's own curve over its pitch, played as a pitch bend, straight in
  **semitones** from its onset to its release
  (`events::score::render`), and every player turns a pitch bend into a ratio --
  `midiratio` of the channel's and the note's bend on the server
  (`event_graph::pitch_def`), `2^(s/12)` where a client sends the values
  itself (`event_curves`), and a per-note pitch bend in semitones in a MIDI
  2.0 file -- so the frequency moves geometrically: halfway up an octave's
  glissando is a tritone, not the mean of the two frequencies. Two tests hold it
  there (`a_glissando_is_straight_in_pitch_and_geometric_in_frequency`, and
  the render's glissando in semitones).
  **Found while listening, and fixed 2026-10-06**: a glissando written from
  the last note of a tied chain -- where it is written -- was lost, since the
  chain sounds as its first note and the glissando was looked up on that one.
  It is now the chain's, and starts at its last note (`Note::gliss_from`):
  the tied part holds its pitch. The terms were also put back to the
  engraver's, at the user's call (bend and glissando are two notations: a
  bend is a curve out of a stretched string's note, a glissando a straight
  line between orchestral notes): the model and the performance say
  `gliss`, as MEI and verovio do; "pitch bend" names only the MIDI message
  a glissando is played as; and the curve of a held note under a hairpin is
  `hairpin`, not a word of the project's own.

- ✅ **A hairpin's level** *(the user, 2026-10-06, in the score editor: a
  crescendo or a diminuendo grows straight from the note it starts on to the
  one it ends on -- in amplitude for now, from the first note's onset to the
  last one's -- and whether it grows inside a note or between notes is the
  instrument's)*. The attacks were already straight in amplitude over that
  stretch. Two things were not. **A hairpin that ended on no dynamic let
  go**: the notes after it dropped back to the level before it, where the
  level it reached holds until the next dynamic -- the curve and the attacks
  now hold it. **Nothing grew inside a held note on a synth**: the level's
  curve is a controller (11, expression), which a synth does not listen to,
  so a crescendo over a held note was heard only at the next attack. Where
  the reading hears a dynamic in the attack and the curve both (`both`, the
  default), a note held under a hairpin now carries it as its own curve
  over `amp` (`Note::hairpin`, rendered as the note's
  automation), from its level at the attack to where the hairpin has taken
  it at its release, straight between; with `attack` -- a struck sound --
  no note carries it. What a good reading of dynamics needs beyond this is
  "Dynamics need a model of the instrument and of hearing", under Future
  directions.

- ✅ **A track's gain automation does not reach its notes** *(the user,
  2026-10-06, trying the standalone session: the track's envelope -- its
  gain -- has to act on a sequence of notes too, whatever the MIDI
  automations and the velocities say; a track's envelopes apply over them,
  and here they do not act, because one is the audio's and the other the
  MIDI's)*. The notes of every box over a sequence play on the multitrack's
  one event lane, and its voices sound through their own `out`, **outside
  the tracks' strips** (`clausters_editing::playback`, `notes`): the strip is
  where a track's gain, its gain curve, its mute and its meters are, so none
  of them reaches a track of notes -- only mute and solo do, by deciding
  what is placed at all. What a track produces is what its strip shapes,
  whether it reads samples or plays notes: the notes' own velocities and
  note-level curves shape each voice, and the track's envelopes apply after
  them, as over a take.
  *(The same day, the user, on the shape: the box of notes makes its sound
  with the synth it has, and the track takes that sound as its input the
  way it takes a segment of audio -- and the node graph may have to be
  reviewed for it.)* So a box of notes is a **source of sound inside its
  track**, as a box of samples is: a slot of the track's group whose
  output is what the strip reads, where today a box of samples is a slot
  holding readers and a box of notes is nothing of the track's. What the
  review has to settle, against the graph as it is
  (`clausters_document::multitrack::nodes::plan`, `clausters_editing::instance`):
  - **a slot whose contents are voices**: a box's slot holds readers made
    once and kept, and a box of notes holds voices made and freed as the
    transport plays -- whether a slot can be a group the event lane makes
    voices in, writing to the slot's own out, or the voices stay on the
    lane and name the bus of the track they sound into;
  - **one lane or one per box**: the multitrack plays every sequence on one
    event lane in the transport's group; a box's voices sounding into its
    track either splits the lane per box (each made in its slot) or gives
    each voice its box's bus;
  - **the curves inside a note**: a note's own curves are graphs the lane
    makes beside its voices (`clausters_editing::note_curves`), and they go
    where the voices go;
  - **a box moved to another track** carries its sound with it, as a slot of
    samples is moved and re-wired (`/graph_moveSlot`);
  - **the synth**: what plays a box is what its events name (their
    instrument, the server's `default` when they name none) -- a box's own
    choice of synth, beside what its events say, is a design of its own.

  **Built 2026-10-06, and what the review settled.** A box of notes is a
  **clip of its track** over a bus of its own -- the clip's strip, with an
  input where the readers are (`clausters_core::mixer::voices_graph`,
  `VOICE_SLOT`) -- so the box has its own gain, mute and curves and the
  track's strip, its curves and its meter are after it, as after a take.
  - **The voices stay on the lane and name their box's bus.** A slot's
    members are fixed by its def and a note's def is whatever its events
    name, so a voice is not a member of the clip: it is told the bus as its
    `out`, the control an event's `out` key already sets
    (`MultitrackPlayback::notes`; a key of that name on a note of a box is
    not read). The bus is the client's (`Op::AudioBus`), handed to the clip
    on `in0`/`in1`.
  - **One lane**, as before, its notes made in a group **before the
    multitrack** (`instance::VOICES`): a voice has to have written its bus by
    the block the clip reads it. It was the tail of the transport's group,
    after the multitrack.
  - **The curves inside a note** go with the voice: a note's graph has the
    controls it is started with as ports, `out` now among them, and the
    channels' instances are made in the same group.
  - **A box moved to another track** is moved as a clip of samples is
    (`Op::Move`), with the bus it had.
  - **Which boxes play notes is the notes' to say.** The document names a
    source and not what is behind it, so `nodes::plan` cannot know; the
    playback plans each box the placed notes name
    (`nodes::plan_voiced`), against the multitrack the last `sync` was of.
    No door changed, so neither client did.
  - **Mute is the strip's.** `placed_notes` no longer leaves a silenced
    box's notes out: they sound into a muted strip, and a note that began
    under a mute is there when it is lifted. A MIDI message and a command
    are still left out of a silenced box, since no strip reaches them.
  - **Two things the built-in `default` needed**, both the server's: an
    `out` control (it wrote buses 0 and 1 as constants, so an event's `out`
    did nothing on it), and a bus analysis that reads `out + 1` as the
    static index it is -- arithmetic over controls and constants -- rather
    than as a barrier the group's sort cannot cross (`docs/auto-order.md`).
  Heard by a render: `tests/multitrack_playback.rs` (a track's gain curve
  over a plain note and over one its own curves shape) and
  `tests/mixer_graph.rs`.

  **What is left**, each on its own:
  - **A def with no `out` control** sounds where it was written to, past the
    track. It is the event convention's own limit and it is stated in the
    books; nothing reports it.
  - **A MIDI message or a command in a box** goes where it names (a
    channel's binding, a node). Routing a bound instrument into the track of
    the box that plays it is not designed.
  - **The roll's own play** (`NotesPlayback`, a transport of its own) is the
    sequence alone, outside any track. Whether a roll opened from a box
    plays through that box's track is part of
    `crates/clausters-document/PLAN.md`, "An application inside another".
  - **A box's own choice of synth** -- the entry in "Future directions"
    below, "A box of notes chooses its synth".
  - **The clients' builders refuse a channel list on a control's bus**
    (`clients/python/PLAN.md`, Found by use), so a stereo instrument with an
    `out` control is written one `out` per side.

- ✅ **A stereo take plays both its sides on the left** *(found 2026-10-06,
  by a render, writing the test of a box of notes on a track)*. A clip's
  readers are one per channel of its source, and its slot wired every one of
  them to the first channel of the clip's bus: the take's right side was
  summed onto the left and the right was silent before the balance. No test
  held a stereo take -- the mixer's were all over a mono one. **Fixed**: a
  reader is handed both channels of the clip's bus (`out0`, `out1`) and
  writes each at a gain its channel says (`clausters_core::mixer::reader_def`).
  Two buses named by controls rather than one worked out as `out + chan`,
  which is what the audio editor's reader does: a bus index a UGen computes
  made its node a barrier for the group's sort, and inside a track that put
  the meters before the strip they read (`tests/mixer_graph.rs`,
  `a_stereo_take_keeps_its_two_sides`). *(The sort reads that arithmetic
  since the entry above was closed, the same day; the two controls stayed.)*

- ✅ **A history step is whole on each structure, not across them**
  *(found 2026-10-08, making a gesture land whole: `domain::edit_all` and
  `clausters_document::apply_all`)*. A gesture now lands all or none, and so
  does each structure's share of an undo or redo step -- the multitrack
  editor's (`MultitrackEditor::apply_step`), the host's multitrack and tree
  (`host::document::carry`). What is not whole is a step whose entry spans
  **several** structures -- a multitrack and a curve edited by one gesture:
  `Editing::step` hands each structure its legs in turn, so a refusal on the
  second leaves the first stepped. A refusal there means the history and a
  structure disagree, which no path is known to produce today. The fix is a
  step that puts back the structures it already stepped when a later one
  refuses -- each leg's opposite direction is in the same entry -- and
  answers the step as not taken.

  **Closed 2026-10-08, the same day**, by keeping rather than inverting:
  `Editing::step` keeps what each member holds before handing it its legs
  (`before_step`), and a structure held by a member that moves nothing puts
  every structure already stepped back (`put_back`), moves the cursor back
  and answers the step as not taken. Keeping is used over the entry's
  opposite legs because a redo's opposite may be a step only its owner can
  run (`a_step_refused_on_one_structure_puts_back_the_others`).

- ✅ **Most of the windows' verbs have no client API** *(found 2026-10-08,
  writing `docs/verbs.md`)*. An application is an API its clients' handlers
  call, and a menu, a key or a tool is one more caller of it -- but of the 76
  verbs in the one verb table (`clausters_editing::verbs`), 42 are reachable
  only from the window: no member of either client does what they do. The
  window's clipboard and editing verbs (`cut`, `copy`, `paste`, `mix`,
  `delete`, `select_all`, `split`, `join`, `quantize`), its view and
  transport verbs (`view_all`, `loop`, `to_end`; `to_start` is the
  multitrack's `rewind` and no other editor's), the multitrack's
  `stop_at_end`, `reset_heights` and `compact_tracks`, and note entry's
  writing and moving keys (`pitch_*`, `chord_*`, the cursor's, `voice_*`,
  `enter_rest`) and the score's `select_left`/`select_right`. The two
  clients agree -- every one is missing from both -- so this is not a
  divergence, and `clients/python/tests/test_verbs.py` keeps it that way.
  **What it needs is a decision before code**: most of these act on what the
  host holds (the selection, the focus, the clipboard, the view), so a
  handler asks the host to perform them, which no command does today -- a
  `/gui_*` command that performs a verb on a window would be one door for all
  of them, against a member per verb per editor. Each row that closes moves
  to `api` in `docs/verbs.md` in the same commit.

  **Closed 2026-10-08, the same day, by the one door.** `/gui_verb <window>
  <verb>` reaches the host's one dispatch -- the one a key, a menu entry and a
  tool end in -- with no pointer, so a verb a script asks for does what the
  window does. Both clients have `editor.verb(name)` over it and a named
  member per verb, one line each (`select_all`, `cut`, `split`, `write("C")`,
  `entry_voice(2)` ...), the way a UGen builder is one line over the node it
  makes; `docs/verbs.md` has no `gap` left. `clients/python/examples/editors/window_verbs.py`
  and its page are the by-eye check.

- ✅ **Quantize does nothing in the notes editor or the multitrack: no
  application gives its views a grid** *(found 2026-10-08, writing
  `editors/window_verbs`)*. The host quantizes to a view's `snap`
  (`structures::boxes::quantize`), and a roll or a lane with no `snap` has no
  grid: the verb is refused as "these notes are already on the grid", from Q,
  the Edit menu, the toolbar and `editor.quantize()` alike. No application sets
  one (`grep '"snap"' crates/clausters-apps`), so a drag does not snap either.
  **A decision first**: the applications' axes are in beats over a tempo map
  and a view's `snap` is one number in its own units, so the grid is either
  carried in beats and resolved through the map where a box lands, or the
  units become beats -- and then whether the grid is the document's (one per
  session, like its defaults) or the window's (a View-menu choice, like the
  notes' view).

  **Closed 2026-10-08, the same day: the grid is in beats, the data the
  document's** (decided with the user). The axis carries a `grid` in beats and
  the host resolves it through the axis' tempo map (`boxes::Grid`,
  `TempoMap::snap_secs`), for every placement a view makes -- a drag, a
  paste, a split, step entry and the quantize. The notes editor and the
  multitrack state a sixteenth until a script or a client chooses another
  (`editor.grid`, both clients); the grid is the window's, like its zoom. What
  a quantize leaves is written into the document, on its beat exactly
  (`TempoMap::settle_beat` on every beat the notes axis reads back). The record
  is `docs/decisions.md`, "A grid is a length in beats".

- ✅ **Inactive-file history and resource routing** (2026-10-18). A shared
  undo could not find an audio file while its window showed an independent
  file, and storage/release methods inspected only the focused file. Route
  history legs by registered object, update that object's playback without
  rebinding the window, account for all orders and keep consumers as separate
  resource roots. A source without a scratch port must not prevent another
  source from spilling. Clipboard replacement must not free a previous
  connection incarnation's reused buffer number.

- ✅ **Audio file navigation carries another file's presentation**
  (2026-10-19, native paired-window review). In the `take` window with
  three mono files, zoom, selection and other presentation changes appear
  in the other files too. Restore each file's own viewport, selection and
  position cursor across file-list navigation, including the host's retained
  widget state. Review the actual window path as well as the core file swap.
  Fixed by retaining observed horizontal and vertical viewports per file and
  restoring them with the incoming file's cursor and selection. Directed
  file-state tests and a native headless host probe cover navigation; the
  native real-window acceptance is recorded above.

- ✅ **Eight-channel playback starts late and stalls the GUI**
  (2026-10-19, native paired-window review). Starting playback in the
  `eight channels` window is delayed and makes interaction slow or stalled.
  Interval samples in this debug run show about 60-62% of one logical CPU
  in the server, including about 44% in `pw_out`, and GUI samples reaching
  about 66%. Separate idle, redraw and playback work, locate the expensive
  path and compare an optimized build before attributing the cause. Acceptance
  requires responsive real windows and prompt playback, not only log success.
  Removed full sample clears and peak scans for unwritten buses, fixed the
  multichannel output alias below and refreshed the release artifacts used by
  the example. The directed native run starts in 128 ms, answers host queries
  within 1 ms and captures the signal with eight matching meters. That run
  measures about 5.2% server / 0.6% GUI CPU idle and 7.4% / 4.6% looping,
  with 100% meaning one logical CPU. Closing the windows stops the example's
  session. Combined hand review remains under the open acceptance above.

- ✅ **Audio paste uses the selection end and leaves the selection visible**
  (2026-10-19, native paired-window review). Copy correctly keeps the
  selection, but paste was observed at its end instead of the position
  cursor, with the old selection still visible. Follow the existing behavior
  rule: paste at the position cursor, clear selection after successful paste
  and keep the cursor at the edit's landing position. Check both host verb
  dispatch and the confirmed operation's projection into the current view.
  Fixed the host's implicit cursor move on sweep release. Release now confirms
  the selected loop span independently, while copy retains selection and paste
  uses the last click. Gesture regressions and the native headless copy/paste
  probe check the position and the cleared selection after confirmation.

- ✅ **Multichannel output aliases private audio buses and corrupts meters**
  (2026-10-19, eight-channel window review). An eight-channel output used
  `OUT:2` through `OUT:7` even on a two-output server. Those indices overlapped
  client audio buses and summed channels back into the editor's input. Connect
  only negotiated device outputs; remaining channels use the output graph's
  private discard bus. A native NRT regression reproduces the wrong amplitude
  before the fix and checks eight distinct channel levels and stereo output
  after it. Waveform capture confirms that the multichannel samples are drawn.

- ✅ **The interactive review launcher keeps the server alive after windows close**
  (2026-10-19). A persistent Python prompt kept the review session, GUI host
  and server alive after the visual review. The example's `run()` now waits
  for all its windows and closes its session in `finally`; review launches use
  that blocking entry point instead of an interpreter left waiting for input.

- ✅ **Meters show the previously playing file after navigation**
  (2026-10-19, native window review). Switching files during playback kept
  the previous file's levels and channel count. The meter now always takes
  its width from the viewed file and reads live buses only when that file
  plays. Viewing another file shows zero without stopping playback; returning
  restores live levels. Rebinding the meter bus also clears held peaks and
  clip lamps from the previous source. Directed transport, host and paired
  client regressions cover navigation and source changes; native manual
  window acceptance is recorded above.

- ✅ **Structural redraw enables an inactive file's play cursor**
  (2026-10-19, native window review). Focus corrections hid the cursor of
  another file's running transport, but the next window definition restored
  an unconditional zero anchor. Use the same viewed/playing-file rule for
  both the full definition and incremental corrections. A failing regression
  reproduced the zero anchor before the fix; directed tests cover repeated
  waveform/stacked redraws, file switches and stopping. The native host probe
  checks the projected anchor after file-list visibility changes during play.
  Native visual acceptance is recorded above.

- ✅ **Saving one audio window rejects the gesture in another**
  (2026-10-19, native window review). Operation classification bypassed the
  ordinary conversation's target ownership check, so a broadcast Save was
  prepared for unrelated editors and emitted a false refusal alongside the
  real completion. Check window/component ownership before classification,
  and unwrap menu verbs only for the owning window. A failing regression
  reproduced the duplicate acknowledgement; directed coverage checks key and
  menu saves across independent contexts and leaves the other file dirty.
  The delayed-completion native visual review is accepted above.

- ✅ **An invalid undo target steps the previous history order**
  (2026-10-19, action-target review). A scripted `step` naming an unknown
  member kept the last selected order; malformed ids selected the shared
  context, and oversized ids could wrap to a valid member. Validate an
  explicit member before selecting or preparing undo/redo, and return an
  ordinary refused step without effects or version changes. Omitted/null
  members retain the existing explicit context behavior. Directed tests
  reproduce the failure and cover invalid numeric, string and boolean ids,
  undo/redo and a valid step after refusal. This does not complete `X20`.

- ✅ **A failed repair leaves the audio file locked without a client retry** (2026-10-20, branch review). When both an edit and its repair failed, adapters discarded the ticket while the runtime retained the lock. Member-scoped repair discovery and paired client retry methods now retain access to recovery without repeating the edit. Exclusive retry claims, repeated failures, original gesture acknowledgement, successful release and invalidation are covered by directed tests.

- ✅ **Pending content confirmation restores old envelope visibility** (2026-10-20, branch review). Showing the gain envelope during a sample edit was overwritten by the prepared contents, leaving an active but hidden points body. Content confirmation and history restoration now preserve current visibility by curve identity; directed core and paired client regressions cover delayed confirmation and redraw.

- ✅ **An undo after a spilled audio stroke does not step**
  (2026-10-21, found running the server's suite while adding its
  profiler). `tests/audio_editor_graph.rs`,
  `application_sources_spill_restore_and_release_without_a_renderer`: after
  two draw strokes on a resident application source, the second spilling
  the first, `{"verb":"step","direction":"undo"}` answers `stepped: false`.
  Bisected to "Read application actions from one definition in every
  window" (`e25ae291`); the test passes on its parent. Nothing else in the
  workspace suites runs this path, which is why it went unnoticed. Undo and
  spill/restore are part of `X24`'s acceptance, so it is fixed before that.
  *Fixed 2026-10-21:* the test was stale, not the editor. That commit gave
  an audio editor's first file an undo order of its own, so a step without
  a member addresses the context's order, which no longer holds it; the
  test now steps its member, as the file's other undo test does.

- ✅ **The `edit_audio` pair reads differently at its end** *(found
  2026-10-22, accepting the audio editor)*.
  `scripts/audit-example-pairs.py editors/edit_audio` reports one call: the
  script waits on `session.gui().wait()`, every window the session opened,
  and the page on `editor.wait()`. Both are the examples' endings (`wait` is
  dropped on both sides), but the script's `gui()` is counted. Either ending
  the script on the editor, as the page does, or teaching the audit that the
  host a `wait` is reached through is part of the ending, makes the pair read
  as one.
  *Fixed 2026-10-22:* the script ends on `editor.wait()`, as the page does,
  and the audit reads the pair as one.

- ✅ **A paste refused for what the clipboard holds says nothing**
  *(found 2026-10-22, the eye pass over `editors/audio_lifecycle`)*. Text
  copied in another program after a copy of samples is what a paste pastes,
  and over a take it is refused -- correctly -- but in silence: Ctrl+V does
  nothing, a script's `paste()` returns as though it had pasted, and the
  window's readings still say `samples` until it publishes them again, since
  the host reads the platform's clipboard only at the paste. Found when the
  steps were copied from one terminal into another, which put each command's
  text on the clipboard between `copy_first()` and `paste_second()`. The
  refusal should be said where a refusal is said, and the readings follow
  the clipboard.
  *Fixed 2026-10-22:* an action the host refuses at its key or a script's
  verb is said on the window's status line with its reason (`paste: the
  clipboard holds no samples`). The fit is the host's reading, made against
  the platform's clipboard as it is at the paste and when a menu opens; the
  owner's readings carry only where a paste lands, so they had nothing to
  follow.

- ✅ **A compressed file opens through a buffer of all of it**
  *(found 2026-10-23, moving the audio editor onto files)*. Since the
  clients became the handler (2026-10-24), a compressed file is not opened
  at all: the application reads WAV, RF64 and W64 in place and refuses the
  rest, and so does `edit`. A part streams
  PCM only (WAV, RF64, W64), so an MP3 or a FLAC is decoded whole into a
  server buffer by `edit`, which the open then writes to the working folder:
  an hour of it costs the memory and the time the files model removes for
  everything else. It should be decoded into the working folder a run at a
  time, as an offline render reads a stream, without a buffer between.
  **Decided with the user (2026-10-28):** the window opens at once and the
  take appears when the decode ends, as a take appears with its peaks; what
  is edited is the decoded copy, and a save of a compressed file is a save
  as WAV, never a write over the original, since nothing here encodes a
  compressed format. Saving in other formats is a later feature (FLAC first:
  lossless encoders exist with licenses this project can take; MP3's
  encoder's license has to be weighed first).
  *Fixed 2026-10-28:* a file whose codec a part does not read in place is
  decoded at open by an offline render that streams it through `DiskIn`
  into `<serial>-decoded.w64` of the working folder with its peaks
  (`renders::decode`); the take is that copy, untitled, named after the
  file opened, and the file opened is left as it was. Neither client
  refuses a compressed file now; `reads_in_place` / `readsInPlace` still
  say which files are read where they are. Heard end to end over an AIFF,
  which takes the same path (`a_file_not_read_in_place_is_decoded_and_heard`).
  A page does not decode yet: see "A page decodes no compressed file when
  it opens".

- ✅ **What the clients' audio coordinator leaves behind** *(found
  2026-10-24, making both clients the audio editor's handler)*. With the
  coordinator gone from the clients, these have no caller in them: the
  Python `_native.Workspace` and `_native.AudioEditorPlayback` bindings,
  `SamplesView` (still exported by both clients' `editing`), and the node
  half of the web client's `src/base/workspace.ts` with its decision ("The
  web client holds its working folder by what it has"), since under node
  the folder is now the native host's. The page half of that module is
  what the page step can hold the application's folder with, so the sweep
  waits for it and closes `X30`.
  *Fixed 2026-10-24:* the page step held the folder through the core
  (`clausters_core::workspace`'s page side), so nothing calls
  `src/base/workspace.ts` and it went with its test and its decision
  (superseded). `_native.Workspace` and `_native.AudioEditorPlayback` went
  with the C ABI symbols behind them and the wasm `AudioEditorPlayback`
  (core ABI v94), and `SamplesView` from both clients' `editing`.

- ✅ **Two playback tests of the application's engine fail now and then under
  a parallel run** *(found 2026-10-24, moving the application's threads
  onto one door)*. `a_loop_moved_while_it_plays_is_crossfaded` and
  `two_loop_switches_close_together_at_its_end_are_not_heard`
  (`crates/clausters-app-engine/tests/playback.rs`) failed once each in a
  few runs of the crate's suite, before the change and after it, and pass
  alone: they drive the engine block by block against a take's reader on a
  thread of its own, so a loaded machine changes what the reader has filled
  by a given block. They should wait for the reader as the engine's cue does
  rather than for time.
  *Closed 2026-10-28:* the tests were right and the engine was not. The
  loop switch's failures were a loop change that landed a block late at
  the loop's end, which a loaded machine made likely by moving the block
  its readers were ready on; fixed in the engine (see "A loop switched to
  another loop near its end plays silence on a machine of one or two
  cores", below). The crossfade test, which turns a loop the same way,
  has not failed since, held to one or two cores; reopen it if it does.
  *Reopened 2026-10-28:* `a_loop_moved_while_it_plays_is_crossfaded`
  failed once more (`playback.rs`, the one jump it expects), in a run of
  the crate's suite beside a build of other crates, and passed six times
  alone right after. The change being tested did not reach it (its take
  is mono into a mono list, read the same by either channel rule), so the
  crossfade has a load-dependent failure of its own.
  *Closed again 2026-10-28, reproduced first:* with every core busy the
  suite failed about one run in three. Two causes, neither the crossfade.
  The test read a wrap landing on a block's last frame as a step in the
  wrong block (its step is the first frame of the next), now allowed. And
  the readers fell short of a machine that busy: the silence was the ring
  out of lead, which the engine did not always count -- a replacement whose
  kept frames ran out before its refill landed was silence counted as
  nothing, natively and in a page. It is counted now (`crates/clausters-server/src/dsp/stream.rs`,
  `crates/clausters-server/src/dsp/disk_web.rs`; `a_replacement_whose_refill_is_late_is_counted_as_starved`),
  and the three loop tests run again a run the engine reports starved, up
  to four times, failing if every run starved (`unstarved`). Under full
  load the suite then failed once in twelve, on the case below.

- ✅ **A peaks read lands after its working folder is gone** *(found
  2026-10-24, the audio editor's acceptance page)*. Closing an editor
  removes its working folder while a level of a peaks file in it is still
  being read for the window, and the host warns `peaks <path>: ...
  NotFoundError` as the read lands. The window is gone, so nothing is
  drawn wrong; the host should forget a file's pending reads with the last
  window reading it rather than warn about them.
  *Fixed 2026-10-28:* the host's answerer forgets what it read of a file,
  its peaks and its spectral summary when the last list naming them is
  forgotten (`Answerer::forget`), so a read still on its way lands on
  nothing and is dropped without a warning; a file another window's list
  names keeps what was read (`a_read_landing_after_its_last_list_went_is_dropped`).

- ✅ **A file of fewer channels is drawn silent where it is played**
  *(found 2026-10-24, moving the take onto a tree)*. A part with no channel
  map over a file narrower than the take is drawn by the host with the
  file's channels in order and silence past them, and played by the
  application's reader (and the server's stitch) with the file's channels
  repeated (`c % channels`): a mono file pasted into a stereo take sounds on
  both channels and draws on one. Two rules for one map, in two places; the
  map a part reads should be one function the drawing and the reading both
  call.
  **The rules, decided with the user (2026-10-28).** The implicit map is
  the mono one: a mono part under a take of any width is heard and drawn on
  every channel, and otherwise a channel reads the file's channel of the
  same number, silence past it. Pasting a block whose width differs from the
  take's, which is refused today, goes by a rule:
  - **mono into N channels duplicates** it on every channel (a map of
    zeros);
  - **N channels into mono mixes** them, the average of the channels so a
    paste never clips;
  - **N channels into M channels takes the channels as tracks**: the block
    lands from a chosen channel of the take (the first when none is chosen),
    only the channels that fit are pasted, nothing is duplicated or mixed,
    and the take's other channels are silence over the inserted span.
  Duplicating and choosing channels are routing, written as the part's map;
  mixing is **rendered** into the working folder, because a part's picture
  is composed from its file's peaks one channel at a time and the peaks of a
  sum do not follow from its channels'. A rule is a function of the block's
  width, the take's width and the chosen channel that returns a map or a
  render, kept in one place, so another rule (a mix with a layout's
  coefficients) is one more function and the paste names which it applies.
  **The rules build one general structure** *(the user's, 2026-10-28)*: a
  channel matrix, a fixed gain for each input channel in each output
  channel, of which a part's map is the routing form (each output reads at
  most one input, at unity). The same matrix is what a track of one width
  playing into a master of another needs (the document plan's "A track is
  as wide as its widest region"), where it is applied as it plays and a mix
  costs nothing to draw. A pan or a balance stays the strip's control and
  out of the matrix: a mono track in a stereo mix is panned under a law,
  while a mono block pasted into a stereo take is duplicated at full level,
  and both are conventions of the field.
  Choosing the channel is a feature of its own ("Working on one channel of a
  take", Future directions); until it lands the paste starts at the first.
  *Fixed in part 2026-10-28:* the matrix is `clausters_core::channel_matrix`
  with the three rules and the implicit conversion, and a part's map is one
  function over it (`clausters_core::segments::channel_map`), which the
  host's drawing, the application's reader, the server's join, the list
  renders and `/buffer_mix` all call; a mono part under a stereo take is
  drawn on both channels now.
  *Fixed 2026-10-28:* a paste of another width goes by `ChannelMatrix::fit`.
  A block the host carried is fitted in memory, exactly, before its file is
  written; segments are routed by writing the composed map into each part,
  reading nothing, and mixed into a mono take by a render through the matrix
  (`renders::convert`), heard end to end as the average of the copied
  channels (`a_stereo_copy_pasted_into_a_mono_take_is_its_average`). Paste
  mixed fits a width the same way. Until a channel can be chosen the block
  lands from the first.

- ✅ **A window closing answers every window's pending action** *(found
  2026-10-25, reviewing the audio editor's code before `X34`)*. The host's
  application thread forgets a closed window by answering every action
  still waiting on a render with "the window closed", whichever window it
  was asked through (`crates/clausters-gui/src/host/audio_app.rs`, `forget`): with
  two editors open, closing one while the other saves raises in the other's
  client, and the save lands anyway. Only that window's actions should be
  answered.
  *Fixed 2026-10-25:* each action waiting on a render is held with the
  window it was asked through, and a closing window answers only its own.

- ✅ **Two new files in one window are one file** *(found 2026-10-25,
  the same review)*. A file the editor makes was named after the buffer
  it was played through, which the application's engine does not have, so
  every new file of a window was the same file of its working folder:
  writing the second overwrote the first, and closing either deleted what
  the other read. *Fixed 2026-10-25:* a made file is named after the
  number it is open under in its editor.

- ✅ **A closed audio window stays in the editing context** *(found
  2026-10-25, the same review)*. A window that closes detaches its view and
  stops its playback, but its member keeps its seat with its files, their
  histories and the takes those name, the last in a registry of the whole
  process (`audio/shared.rs`), so the application's memory grows with every
  window opened and closed over its life. A member whose window is gone
  should leave the context and let go of what only it named.
  *Fixed 2026-10-25:* a window's member leaves the context with it
  (`Editing::forget_audio`): every file it holds is closed with its
  history, the takes and renders only it named are let go, and its seat
  keeps an editor with no file.

- ✅ **A loop switched to another loop near its end plays silence on a
  machine of one or two cores** *(found 2026-10-27, by CI's synth-only
  job, and reproduced with `taskset -c 0,1` on the test binary of
  `crates/clausters-app-engine/tests/playback.rs`)*.
  `two_loop_switches_close_together_at_its_end_are_not_heard` fails the
  same way on every run held to two cores: on the third pass, where the
  switch turns on another loop, 37 blocks from block 640 are silence
  where the take's frames should play (over the fed stream; over the
  reader's own thread on an earlier CI run). It passes on every run with
  more cores, and it fails the same with the readers polling every 2 ms
  as with them woken, so it is not how a reader waits. What is open is
  the diagnosis: which turn the readers miss when their threads share two
  cores with the one that plays, and whether a person hears it on a
  small machine.
  *Fixed 2026-10-28:* the readers missed no turn; the transport took the
  wrong one at the loop's end. A loop change whose readers were ready on
  the block that ended on the loop's end landed a block late: wrapping
  first with the old loop (the readers held the new loop's start), or,
  put in place on the end itself, never wrapping at all. The engine now
  lands a ready change on the wrap before it, and wraps at once a loop put
  in place on its own end (`server::engine`, `cross_edge`, `edge_due`).
  Few cores only changed which block the readers were ready on.

- ✅ **A page decodes no compressed file when it opens** *(found
  2026-10-28, decoding a compressed file at open)*. The decode is an
  offline render whose `DiskIn` streams the file, and in a page `diskIn`
  streams WAV only (`clients/web/docs/src/platform.md`), so the same open
  that decodes natively fails its render in a page. The page's render
  worker should stream a compressed file through the decoder from its top,
  as a native render does; a span of one is still not a file, but a decode
  reads it once, in order.
  **Fixed 2026-10-30.** The decoder a native `DiskIn` streams through is
  one module (`dsp::decode`), and a page's offline `DiskIn` uses it for a
  file that is not read by arithmetic: opened through the render's files,
  decoded packet by packet from its top as the ring has room, the start
  thrown away as it is decoded, and opened again to loop.

- ✅ **`edit(SoundFile.empty(...))` is refused, though both books say it
  opens silence** *(found 2026-10-28, reading the client's check while
  decoding compressed files)*. The editor's constructor refuses a file with
  no path in both clients, and the window's open takes a path or none, so
  the silence the books describe (its first save asking for a path) is
  reached only by `new_file` on an open editor. Either `edit` opens an
  empty editor and adds a new file of that shape, or the books stop saying
  it.
  **Fixed 2026-10-30, as the books say** (decided by the user): a file
  with no path opens the editor with none and adds a new file of its
  shape (`new_file`), whose first save asks where in the Save as form.

- ✅ **The second audio editor window does not play** *(found 2026-10-28
  by the user, in the native eye pass of `G44c`)*. Two windows opened from
  a script, `edit(a)` then `edit(b)` over two ten-minute stereo files: the
  first plays, the second's play does nothing. Not looked into yet; the
  lifecycle example plays in both of its windows, so what differs (the
  length, the order of opening, the files) is the first thing to find.
  *Fixed 2026-10-28.* Not the second window: whichever played second was
  silent, its transport rolling over nothing. The engine an application
  holds keyed its readings by the member's name for a file, and every
  window numbers its files from one, so the second window's take was read
  into the first's buffers and its readers played buffers nobody fed. The
  readings are keyed by member and file now (`HeldEngine` takes the
  member), and a window's close lets go of all of them, which it never
  did. `a_second_window_plays_on_the_engine_the_first_holds`.

- ✅ **A save that cannot fit its file fails late, and its message is cut**
  *(found 2026-10-28 by the user, saving a take pasted to four and a half
  hours over the `.wav` it was opened from)*. Six gigabytes of stereo float
  do not fit a WAV, and the render found it at 40 %, after writing four:
  `pcm` refuses a WAV past 4 GB only at the write that crosses it. The
  field's answer is RF64, the WAV extension made for exactly this, kept
  under its `.wav` name: a save into a `.wav` that will not fit is written
  as RF64 (decided 2026-10-28), and the length is known before the render
  starts. The status line shows the refusal cut at the window's width, so
  the reason never reached the screen; it was read in the host's log.
  *Fixed 2026-10-28.* Every WAV written keeps an RF64's room, a `JUNK`
  chunk the size of a `ds64`, and its header is rewritten at the close as
  an RF64 in place if the body outgrew 32 bits (`pcm::header`): one rule
  for the native writer and a page's writer in pieces, so no length needs
  knowing before the render and nothing is refused. A render that fails
  says the file by its name and the reason after it, once.

- ✅ **A save cannot be cancelled** *(found 2026-10-28 by the user, the
  same save)*. The progress window's Cancel stays inactive and the status
  line reads `call_off refused`. A save renders into the working folder
  and moves its render over the file only when it is done, so a save
  cancelled before the moves leaves the file as it was and the partial
  render to delete: it is as cancellable as any other render, and a long
  take is when it is needed.
  *Fixed 2026-10-28.* The call-off reached the application, which checks
  it before each step, and a save is one render: a take of hours was
  written to its end before the call was heard. An offline render now
  checks it after each run, a second of the score
  (`render_to_wav_while`), and the save's render is let go there.

- ✅ **A lane's commands skip the queue a cue holds** *(found 2026-10-29,
  putting a box of notes on the application's engine)*. The engine an
  application holds keeps the commands that follow a cue until the disk
  readers are ready, so a play waits for its first blocks; `EngineMedium`
  hands a lane's `new`, `set` and `free` straight to the engine's lanes
  instead, so a lane set after a cue and before its play is fed ahead of
  the commands queued behind that cue. Nothing heard so far depends on the
  order, since a lane is fed from the transport's position; a play that
  starts a lane and a cue in one turn should keep the order it was asked
  in.
  **Fixed 2026-10-30.** What waits for a cue is a list of commands and
  lane changes (`Waiting`), and a lane made, set or freed while a cue is
  not over goes behind it, as a command pushed then does; the cue's end
  carries them out in the order they were asked. The medium also pushed
  the commands built before a lane's change past the queue (`send`), and
  now pushes them behind it.

- ✅ **A roll's notes member outlives its window** *(found 2026-10-29,
  giving the application's roll a transport)*. Closing a roll frees its
  playback and its transport, and the notes member stays in the editing
  context with the editor it held. Its edits are in the history shared with
  the multitrack, so the member cannot simply leave: an undo walked from
  the multitrack's window over one of them must still find what it edits.
  What it should become when its window goes (released once the history
  names it no more, or kept and reused by the next roll over the same
  sequence) is still to decide.
  **Fixed 2026-10-30: kept and reused.** The seat stays, as an audio
  member's does, and the context notes it as having no window
  (`forget_roll`); the next `open_notes` over the same sequence takes that
  seat with a new editor, so a box opened and closed any number of times
  holds one member. Releasing it once the history names it no more would
  add a walk over the history for the cost of one editor.

- ✅ **The multitrack's handler marks nothing** *(found 2026-10-29, moving
  the clients onto the application)*. The clients' own multitrack editor had
  `selected`, `select` and `unselect` over the boxes, read off the picture it
  held; the application's editor answers no verb for the boxes the hand holds,
  so the handler has none in either client. The audio editor's handler marks
  through its application, which is the shape to follow.
  **Fixed 2026-10-30.** The boxes held are the window's, as the old
  editor's were, and the application never sees them: the host answers a
  multitrack window's query `selected` (the regions' ids) and its action
  `select` (`regions`) from the window's widget, before the call would
  reach the application (`Host::multitrack_marks`). Both clients'
  `MultitrackEditor` take the marking mixin again over those two calls.

- ✅ **A box of samples is not the audio editor's view of its take** *(found
  2026-10-29 by the user, zooming into a box of the multitrack on its
  application: the peaks stay at the bucket they first came at, and the
  samples are never reached)*. The audio editor draws a take through the
  signal view's slot, which notes what of the span it shows its summary
  does not answer (`frame::owed`), and the host reads that finer -- a finer
  summary, then the samples. The multitrack draws its boxes another way:
  each take's signal body into the mesh, a join span by span from the
  takes it reads (`draw_spans`), and a spectral box through texture bodies
  of its own. None of the three owes anything, so nothing finer is ever
  asked; natively it never showed while a take was a mapped server buffer,
  read whole. **The fix is the view, not the read**: a box is the audio
  editor's view of its take, placed -- its slot keyed by the take, drawn
  over the box's rectangle on the box's window onto the take (its start,
  its rate, its loop's runs), owing and landing as the audio editor's
  does. A join is a list of parts like the audio editor's take, so it is
  drawn as one too, and the spectral view, the layers and the zoom to the
  samples come with the view rather than being written again. What the
  multitrack keeps is what is its own: where a box is, its frame, its
  fades' veil, its label and its grips.
  Fixed so: each box holds the signal element the audio editor draws with,
  made from its take's body and drawn through a slot keyed per box with
  the box's window onto the take (`SlotFrame::Signal`'s `placed`); a read
  lands on the view whose key asked for it (`Element::picture`), and a
  join is a list of its parts. The summary is shared, so a second box of a
  take costs what its zoom holds.

- ✅ **A spectral box over a list reads no columns** *(found 2026-10-29
  making the boxes the audio editor's view)*. A box's view draws a
  spectrogram as the audio editor's does, and over a server buffer's
  samples it analyzes them; over a list -- every take on the application --
  the columns of what is on screen are asked and placed by widget
  (`Owed::Columns`, `place_columns`, `place_column_texture`), never by the
  key of the view that owes them. Keying that path as the reads past a
  summary were keyed is what a spectral view of the multitrack waits on,
  with the verb that offers it.
  **Fixed 2026-10-29.** A column ask carries the picture's key and is one
  per picture, its analysis read off that picture's slot
  (`Element::picture_slot`), and its columns land in that picture's slot.
  The dark column a list's spectrogram starts from is one function
  (`frame::dark_columns`) that the window's view places when its list is
  known and a box's view hands over in its own fill. The multitrack
  application offers `view_wave` and `view_spectrogram`, the audio editor's
  verbs, which set the widget's `view`; the widget makes each take's body
  again in it, carrying the list's key as a redefine does.

- ✅ **The multitrack's cursors are not the audio editor's** *(found
  2026-10-29 by the user, the same pass)*. Placing the position cursor and
  what a play, a stop, a loop and a pass that ends do with it are written
  for the audio editor (`docs/app-behavior.md`, "The cursor moves the
  music" and the rules beside it) and carried out by its playback
  (`audio_playback::space`, `Pass`, `follow`, `cue`, `locate`); the
  multitrack's playback has its own versions of each, in seconds, and they
  differ. The rules are one: the policy moves where both playbacks read it,
  and the multitrack keeps only the unit it counts in.
  **The shape, decided 2026-10-29:** a module `clausters_editing::pass`
  holds `Pass` (`Until { end: Option<u64>, back }`, an end of `None` being
  a multitrack pass that runs on), `space(looping, selection, cursor,
  end: Option<u64>)`, and `Passes`, the rolling and looping state whose
  `play`, `set_pass`, `follow`, `resume`, `pause`, `stop`, `cue` and
  `locate` answer transport `Op`s through a frame-to-sample crossing the
  playback hands in. `AudioEditorPlayback` keeps its focus and viewed-file
  rules and carries `Passes` out on the file in focus. `MultitrackPlayback`
  drops `play_pass`, `set_loop` and its own `cue`, counts in samples at its
  rate, and keeps of its own only `End` (open, the contents, a marker:
  what it hands `space` as `end`) and re-marking a pass that runs to the
  contents when a sync moves them. The multitrack editor's `selection`
  let go puts the cursor at its start and follows the loop, and a click
  moves the music while it plays, as the audio editor's gestures do; the
  coordinator (`multitrack_runs`) computes the pass with `space` from the
  range, the cursor and the playback's end.
  **Fixed 2026-10-29** in that shape, with three changes found on the way.
  `Passes` also holds what both coordinators repeated: `place` (a cursor
  placed where it plays moves the music) and the pause a play resumes,
  which the audio editor's coordinator kept as a flag of its own.
  `MultitrackPlayback::space` reads the pass itself, handed a `View` in
  samples, because the end is its own: the `End` for a pass that stops,
  and the contents for a loop over no selection, which repeats them as it
  did before whatever the end says. It re-marks a pass over no selection
  only when the pass moves.

- ✅ **The roll's passes are not the shared rules** *(found 2026-10-29,
  fixing the entry above)*. The notes editor's playback
  (`notes_playback`: `play_pass`, `set_loop`, `cue`, `stop`) still has its
  own version of the space bar's pass, the loop switch and the cursor, in
  beats. It moves onto `clausters_editing::pass` as the multitrack's did:
  its unit is the beat, crossed to the transport's samples by the tempo,
  and what it keeps of its own is the sequence's end.
  **Fixed 2026-10-29.** `NotesPlayback` keeps its calls in beats and
  carries them out through `Passes`, the beat crossed to a sample at the
  edge; `View` moved to `pass` for both playbacks. Stopped, it marks
  nothing (the next play reads the end), and a pass over no range follows
  an edit of the notes. The roll's coordinator asks the engine whether it
  rolls before acting, and a cursor placed while it plays moves the music
  (`place`).

- ✅ **A box drawn as its page opens its roll** *(found 2026-10-29 by
  the user, the eye pass over the multitrack on its application)*. With the
  boxes of notes drawn as scores, a double click on one opened the score
  editor over its sequence while the multitrack was a client's; on the
  application it opens the roll, since the application's thread holds no
  score window. Waits on "The roll and the score editor as applications of
  their own" (Future directions). *2026-11-02:* that entry is done, so this
  one waits on nothing: the application holds score windows now, and a page
  opens `over` a sequence a roll shows. What is left is the multitrack's
  double click (`MultitrackEditor`, the `open` tag, which names only a
  sequence) asking for the view the box is drawn in, and the host opening a
  score member over the box's sequence as it opens a roll.
  *Fixed 2026-11-07*: the double click's `open` says whether the box is
  drawn as its page (`MultitrackEditor::draws_pages`: the view and a bound
  engraver, the condition the drawing reads), and the host opens a score
  window over the box's sequence beside the multitrack, in its order and
  gone with its session, as it opens a roll
  (`a_box_drawn_as_its_page_opens_its_page`).

- ✅ **A page's multitrack draws no box as its page** *(found 2026-10-29,
  the same pass)*. The application hands the multitrack an engraver the
  first time its boxes are drawn as scores, made from the engraver the
  native host links; the page's application build linked none, so there
  a box stayed a roll. *Fixed 2026-10-31: the application asks the page's
  engraver worker.*

- ✅ **An untitled multitrack's Save asks for nothing** *(found 2026-10-29,
  the same work)*. A multitrack handed over whole has no file, and Save from
  its window says "save it as" on the status line rather than opening the
  Save as dialog the audio editor opens; a script's `save(path)` names one.
  **Fixed 2026-10-30.** The window's Save and Save as are the multitrack
  editor's verbs (`save`, `save_as`): Save writes where the session saves
  (it did nothing from the window before, with a file or without), and
  with no file yet it opens the Save as form, the shared mechanism's
  (`multitrack::dialogs`), whose `OK` writes there and makes it where
  later saves go. A window saves unless it was opened read-only (`saves`),
  which is no longer read off whether it asks before closing.

- ✅ **A restored session stays dirty because its counters advanced**
  *(found 2026-10-30 while checking a retained session's undo)*. Comparing a
  saved session directly with its current snapshot counts `Multitrack.version`
  as contents. An edit followed by its inverse restores the contents but
  advances that counter, so the close/save reading stays dirty. Event-id
  watermarks have the same distinction. Compare contents independently of
  these counters while preserving them in the written snapshot; test an undo
  back to the checkpoint, including a sequence edit and an inactive session.
  **Fixed 2026-10-30.** Checkpoints compare contents independently of revision
  counters and event-id watermarks. Written snapshots retain the advancing
  values; restored sequence contents and an inactive session are covered.

- ✅ **The audio editor does not ask before unsaved work goes** (found
  2026-10-31, moving the rule for a window's file into `closing`). The multitrack
  and the score editor ask through `closing::close` and `closing::change_file`;
  `AudioEditor` implements neither `asks_to_close` nor `unsaved`, so a window the
  host holds alone closes a file or itself with its edits and says nothing,
  although X25 asks the last holder to follow the common rule and the Python
  docstring says it asks. It holds several files, so the form has to say which
  it asks about, and its Save is a render. Its history already keeps the rule:
  each file has its own, and New and Open add files, letting nothing go.
  **Fixed 2026-10-31**: a window no client holds asks, by `closing`'s rule, about
  the file it shows. Close file asks about that file alone; a close brings each
  file with changes into view in turn, and Don't save and Save go on to the
  next. A Save lets what waits go only once its store is confirmed, and over
  what it wrote.

- ✅ **A sound file opens in two audio editor windows of one host**
  *(found 2026-10-30, making a session file open once in a host)*. A
  multitrack's session is open in one window of a host and an open of it
  brings that window forward; the audio editor still opens a file another
  of its windows holds, so two windows edit one file with two histories
  and the second save writes over the first. The audio editor's window
  holds several files, so the open finds the window and the file in it
  (`Editing::window_holding_file` is the multitrack's half), focuses
  that file and brings the window forward, from File > Open, a client's
  `/gui_app_open` and `--audio`. **Acceptance:** the same file opened from
  each of the three, written two ways, is one window and one history.
  *Fixed 2026-11-02.* A file read into a window (`Task::Read`, which File >
  Open and a script's `openFile` share) is looked for first in every audio
  member's list (`Editing::audio_file_holding`, over the path a save writes
  and the compressed file a take was decoded from): one this window holds
  is focused, and one another holds is a `front` effect the host turns into
  that window's focus and raise. The host's open (`/gui_app_open`,
  `--audio`) answers the holding window the same way.

- ✅ **Three handlers hold the door's code** *(found 2026-10-31)*. In both
  clients `AudioEditor`, `MultitrackEditor` and `HostedEditor` each hold the
  opening, the closing and the history a window has. `HostedEditor` is the
  general one; the other two should take it, which `X27`'s audit of one owner
  per contract would otherwise find.
  *Fixed 2026-11-02 (`X27`)*: in both clients the audio editor and the
  multitrack are `HostedEditor`s, keeping only what is theirs (how each opens,
  what the multitrack hands back when its window goes, the audio editor's undo
  of the file in focus). `MultitrackTransport` moved beside `HostedEditor`, as
  in Python, so the web modules import no cycle. Both gained what the general
  handler has: `id` is the window's number in both, the multitrack has
  `dirty`, `on_change` and the history's readings, and its `undo` and `redo`
  carry the step to its end and answer whether anything moved, as a roll's do,
  rather than only asking the window.

- ✅ **`a_loop_moved_while_it_plays_is_crossfaded` fails now and then**
  *(found 2026-10-31, running the app engine's tests beside other builds)*.
  `crates/clausters-app-engine/tests/playback.rs` paces its blocks with real
  sleeps and failed in about one run of six under load, on the commit before
  the work at hand as well; alone it passed eight of eight. What is open is
  whether the test is sensitive to its pacing or a moved loop can step when the
  reader falls behind. **Acceptance:** the assertion's output from a failure
  says which, and the test holds under a loaded machine.
  *Closed 2026-11-12 (`crates/clausters-server/PLAN.md`, `R18`)* by taking the pacing out of
  the question: the test no longer sleeps between blocks but waits for the
  take's reader to fill (`AppEngine::fill_readers`), so its run is the same
  on an idle machine and a busy one. Fifty runs in a row passed under eight
  busy threads. No failure's output was ever caught, so which of the two it
  was stays unknown; a failure from now on is not the pacing's.

- ✅ **The clients' walk of steps keeps a move no save hands it** *(found
  2026-10-31, verifying the save's moves)*. `clients/python/clausters/_steps.py`
  and `clients/web/src/steps.ts` carry a `move` step with their own rename, which
  neither rolls back nor crosses filesystems as the application's walk does
  (`clausters_core::files::move_file`). A save is the host's now, and it is the
  only maker of a move, so the branch looks unreachable. `X27`'s removal of
  obsolete coordination decides: gone from both clients, with a test that nothing
  hands one out.
  *Fixed 2026-11-02 (`X27`)*: not only the move. Every step that works on files
  (a render, a store, a move, a measure) is the application's, and the clients'
  walk, which only a roll's playback still uses, carried all four. They are gone
  from both, with the options only they read (a render's progress, calling
  renders off, the per-endpoint lock); a file step that reaches a client is
  refused, naming it, before anything of its batch goes out
  (`tests/test_steps_walk.py`, `file-render.test.ts`).

- ✅ **A multitrack's window does not say whether its session is unsaved**
  *(found by the user, 2026-10-31, in the eye pass of `X25`)*. The editor knows
  (`MultitrackEditor::unsaved_at`, what its close form asks by), and nothing on
  screen shows it, so a save or an edit since the last one is seen only by what
  the close form does. Which mark, and whether every application's window wears
  the same one, is to be decided with the entry.
  *Fixed 2026-11-02.* The mark is a `*` leading the window's title, the
  desktop convention for a document window with unsaved changes, and every
  application wears it by one rule (`closing::shown_title`): only a window
  that is the work's only holder, since a client's loses nothing by a close.
  `Editing::window_title` reads it (the multitrack and the score through a
  reading cached by version, as the comparison is not a pointer's cost), the
  host sets it on the window after every run and publishes the tree with it,
  and a window's `title` prop is now set live (`HostEffect::Retitle`: a
  desktop window's title bar, a page's canvas label). Host tests over the
  audio editor and the multitrack: an edit marks, a save clears, an undo past
  the save marks again.

- ✅ **The roll's conversion asks nothing in its window** (2026-11-09, closing
  `X35`). Entering notation over a sequence written as no notation converts
  it with the reading the sequence stores (`notation.reading`) and the
  writing its parts say; a client gives a meter, a division and a writing to
  `NotesEditor.to_notation`. `X35.7` asked for a dialog in the window that
  gives them before the conversion, through `crate::forms`, which numbers its
  widgets by the caller -- and the notes editor's window is numbered by its
  one roll today. Until then a hand in the window converts with what the
  sequence says, and sets another reading from a script. *(Fixed
  2026-11-09: the roll's window names its dialog's widgets for its caller
  to number, as the score's does; `notation_mode` over a sequence written as
  no notation opens "Write as notation", holding the meter, the shortest
  value and the writing the sequence says, and converts at OK. The shared
  forms gained a field chosen among options, the host's `choice`. A
  script's `mode` converts with the stored reading before the verb, so it
  is never left waiting on a dialog.)*

- ✅ **The roll's two modes are not yet an editor a hand can trust**
  (2026-11-09, the user's first eye pass over `X35` and `X36`, on the score
  of `examples/notation/score_editor.py` rendered, and the same score read
  back from a Standard MIDI File). The user reordered notes, joined them and
  tried the new verbs by hand; what that showed, and what is still to do:
  1. **The gestures of editing are not defined per mode.** What a press, a
     drag, a resize, a join, a delete and each mark verb do has to be
     written down for every combination: MIDI or notation, monophonic or
     polyphonic. Today each rule was added where it was needed, and the four
     cases were never set side by side. The table goes in
     `docs/app-behavior.md`, and every rule in it gets a test.
  2. **The new verbs have to be reviewed one by one**: join and unjoin,
     monophonic, slur, slur joined, tie, staccato, pedal, the voice and
     staff verbs, the writing of the polyphony, and the conversion with its
     dialog. Which notes each takes, what it refuses and why, and what the
     roll shows afterwards.
  3. **A join is drawn between notes out of order.** After notes were
     reordered by hand, the join lines cross in an X between notes of one
     line (bars 2 and 3 of the rendered score). Whether the joins name the
     wrong notes or are only drawn wrong is to be found out. *(Fixed
     2026-11-09: both. A note moved to start at or before the note it went
     on from kept the join, so the link ran backwards; the document now
     takes such a join away on any edit, and the slurs of a written line
     follow. And a join between notes that overlap was drawn from the
     first's end back to the second's start; it is drawn down at the
     second's start.)*
  4. **What a note sounds inside what it is written reads as something
     else.** The sounding length is a thin light bar at the foot of the
     written box, so a staccato looks like a selection or a stray mark
     rather than the note itself, shorter. *(Fixed 2026-11-09: what sounds
     is the note, closed by a solid edge, and the rest of the written value
     is emptied and framed dotted -- legible whatever the velocity fill.)*
  5. **The voices are not told apart**: every note of the rendered score is
     drawn in one colour, where the voice tints were meant to show them.
     *(Not a drawing fault, 2026-11-09: a second voice is tinted; the notes
     the hand made overlap in the one voice the score has, which is item 1's
     question of what a polyphonic edit in notation mode writes.)*
  6. **The roll's labels collide and one is wrong.** The axis' corner
     label (`MIDI 1.0`) is drawn over the ruler's first bar number in both
     modes, and it says `MIDI 1.0` while the roll is in notation mode.
     *(Fixed 2026-11-09: the label is kept inside its cell, smaller and then
     cut short, and the notation mode sends none.)*
  7. **The status line shows a raw sample number** (`locate 132641`) after
     a click on the ruler, which is a diagnostic and not a reading.
     *(Fixed 2026-11-09: navigation -- a locate, a selection, a view --
     leaves no line, in every window; the picture shows it.)*
  8. **A note at the bottom of the pitch window is cut** by the lane under
     the plane (the last note of the rendered score, bar 4). *(Not a fault,
     2026-11-09: the window had been zoomed and panned by hand, and a note
     on its way out of the pitch window is cut where it leaves rather than
     pushed onto a row that is not its own; the window a roll opens on holds
     every note with air around it.)*
  9. **The MIDI roll numbers bars it does not draw.** Over a sequence that
     states no meter the ruler counts `bar:beat`, while the plane draws no
     barline; the two have to agree. *(Fixed 2026-11-09: the plane bars
     every bar the ruler counts.)*
  10. **The data of the events being edited cannot be seen.** The picture
      alone does not say what a note holds: its velocity, its channel, its
      keys past pitch and time, and in notation mode almost everything a
      page writes (the written value, the spelling, the staff and voice,
      the articulations, the dynamic, ties, slurs, pedal, the tuplet). A
      roll needs an inspector of the selected events, read from the
      sequence and edited through the same intents, in both modes.
  11. **The rest of the application has to be gone over again**: more
      faults are expected beyond these, and the two windows over one
      sequence, the box's roll in the multitrack and the page beside the
      roll are the first places to look.

  *Taken into milestones 2026-11-10*: items 1 and 2 are `X37`, item 10 is
  `X38`. *Item 10 done 2026-11-10 with `X38`*: the inspector and the list
  of events. *Items 1 and 2 done 2026-11-10 with `X37`*: the table of
  `docs/app-behavior.md`, "The roll's verbs, case by case", and its review. Item 11 stays open here, and is a pass over the application once
  `X37` to `X42` have changed it. *Item 11 begun 2026-11-10*: two rolls over one sequence (MIDI and
  hertz) checked by script -- the pitch line, the lanes and their tabs, a
  ramp, a curve added from the other window -- found Ctrl+Z in the second
  doing nothing after an edit in the first (its actions were not read again;
  fixed the same day, `docs/app-behavior.md`, "What one window does moves
  what every window offers"); the page beside a roll was checked with `X42`'s
  `phrase`. *Item 11 done 2026-11-10*: the box's roll in the multitrack,
  once its window could be captured headless (`crates/clausters-gui/PLAN.md`, Found by
  use, "A capture of the multitrack example's window never answers,
  headless"). The pass found that a client could not reach the roll a double
  click opens, which the decision of 2026-09-28 had given both clients
  (`open_roll` / `openRoll`, lost when the multitrack moved into the host;
  restored, answering the roll's notes editor); that the roll kept no
  selection for a client; that Ctrl+Z in the multitrack put the box's notes
  back and left the roll drawing the edit; and that a multitrack closed left
  its roll's member open -- all fixed the same day, the last two as rules of
  `docs/app-behavior.md`. What it found in the conversion is the entry
  below, "A performance's joins are lost when the roll writes it as
  notation"; the slurs' drawing stays with `X42`.

- ✅ **Entering notation mode moves a roll's view to its last note**
  (2026-11-10, the pass over the box's roll; the host of the day before does
  the same, so it is older than that day's work). A roll opened over a
  sequence written as notation shows every note in MIDI mode; switched to
  notation mode (`mode = "notation"`, the View menu's entry), the time view
  jumps so that it starts at the last note, and every note before it is off
  the screen -- a roll over a box's sequence does the same. What moves the
  window is to be found out: the mode changes no prop of the time view, so
  it is the host's group of the roll's time axis, rebuilt or refitted when
  the window's tree changes for the notation chrome. *(Fixed 2026-11-10: the
  notation mode draws the last note at its written value, which moved where
  the notes end just past the window's right edge, and the host pages a
  roll's axis forward when its content runs past that edge -- the rule for a
  roll written into live. An application's roll now says its window is the
  reader's (`autofit` off), as the multitrack's does, and the rule is in
  `docs/app-behavior.md`.)*

- ✅ **A performance's joins are lost when the roll writes it as notation**
  (2026-11-10, the pass over the box's roll; a roll over a client's sequence
  does the same). Two notes joined in MIDI mode are one line, and entering
  notation mode converts the sequence (`EventsIntent::ToNotation`): the page
  is rendered afresh, its events have new ids, and the performance's joins
  are not read into it, so the line is two attacks after the conversion and
  `pitch_line` answers one run more. In notation mode a join is what a
  joined slur writes, so what is open is whether the reading turns a join
  into a joined slur, or the conversion carries the joins over to the events
  that are the same notes. *2026-11-10, the user*: neither is taken yet; it
  waits on Future directions, "What a sequence is, as a thing that is
  edited, and what a change of representation keeps". *Decided there the
  same day*: a change of format is a conversion of the file into another,
  so this becomes what that conversion writes of a performance's joins.
  *2026-11-11, with `X44`*: the conversion makes a copy, so the performance
  keeps its joins; what is still open is whether the page the copy is
  writes them as joined slurs.
  *Decided 2026-11-11, the user*: **a join has no place in MIDI**; it is a
  thing of a page and of an event sequence for the server. No MIDI file
  brings one (a note-on there is always an attack), so every join a
  sequence holds was made in the document: by the roll's `join`, by a
  page's slur played, or by a pattern's voice that `continues` a node. What
  that asks:
  1. **A page writes a held note in two ways, and only one is a join.** A
     tie is metric writing: one note, one event. A slur over different
     notes is articulation, the one join a performance plays. Both are as
     the document already has them.
  2. **The roll's `join` over MIDI notes holds one pitch on**: two notes of
     the same `midinote` become one note, and notes of different pitches
     are refused. It writes no `joins` in a MIDI format.
  3. **Converting to notation**: a join into the same pitch is one long
     note, and where its ties go is the page's metric writing, which is
     `crates/clausters-notate`'s and is not built; a join between
     different notes is a slur that joins.
  4. **Converting to MIDI** leaves no `joins` in the copy: a join into the
     same pitch is one note, as in 3, and a join between different notes
     is a new attack.
  5. **An event sequence keeps its joins**, as the server plays them.
  The Standard MIDI File and Clip File writers drop `joins` today; once a
  MIDI sequence holds none, that drops nothing.

  **Done 2026-11-11.** The document says it once
  (`clausters_document::events::articulation`): `held_on` makes a join into
  the same pitch one note (the inverse of a split: the length, the curves
  after the first note's, what went on from the second), `said_in_midi`
  does that and attacks every other join, and `carry_joins` writes a
  performance's joins between different notes onto the page it is written
  as, as slurs that join. A sequence in a MIDI format holds no join after
  any edit, a spec given included; `join` there holds one pitch on, whether
  the notes touch or not, and refuses two; `as_midi` and the conversion to
  notation say joins as their format does. Where the ties of the long note
  go is the reader's today, and `crates/clausters-notate`'s once it is
  built.

- ✅ **`a_page_s_marks_are_drawn_with_the_engraver_s_symbols` fails with the
  notation features on** *(found 2026-11-10 running `clausters-apps` with
  `--features notation`)*. It expects `"\u{e4a0}-"` and gets
  `"\u{e4a0} -"`; it fails the same before the id work, and passes in the
  default feature set, which does not build it.

  **Fixed 2026-11-10, the same day.** The display panel made a note's marks
  travel one by one with a space between, for the roll to lay each out, and
  the test, built only with the notation layer, kept the joined form; the
  host's own reading test did too. Both state the wire as it is now.
  `check-features.sh`, which CI runs, builds that set, so the next push
  would have caught it.

- ✅ **The host opens no file in the roll** *(the user, 2026-11-10, the eye
  pass after `X43`)*. `clausters-gui` has a flag for each application but
  the notes editor: `--session`, `--score`, `--audio`. So a MIDI file or a
  score cannot be opened in the roll from the host, and the roll's window
  has no File menu that opens one either. It should open a Standard MIDI
  File, an MEI file and the other formats the engraver reads (MusicXML,
  ABC), as `--score` does. The flag's name is the next entry's.
  *Begun 2026-11-10*: `clausters-gui --roll [file]` opens the notes editor
  over a Standard MIDI File or a MIDI 2.0 Clip File (told apart by the
  header) or a score the engraver reads, read as the sequence it plays as
  (`events::score::played`, the score editor's own reading), or over an
  empty sequence. Open: the roll's File menu, and saving -- both are the
  file's, so they come with "What a sequence is, as a thing that is
  edited, and what a change of representation keeps" (Future directions).
  *Done 2026-11-11 with `X44`*: the roll's File menu opens, saves and
  closes its file, and `--roll` saves to `--save-to`.

- ✅ **The host's flags name the applications by an old word** *(the user,
  2026-11-10, the same pass)*. `--session` opens the multitrack because it
  was once the only application with a session, which no longer holds:
  every application has one now. The user proposes `--roll` for the notes
  editor (short and clear), and a name for the multitrack's flag that says
  what it opens; and asks whether its file could have an extension of its
  own (`.tks` was suggested) rather than `.json`
  (`clausters_apps::multitrack::dialogs::SESSIONS`). To decide: the flag's
  name (`--multitrack`, `--tracks`), the extension, whether `--session`
  stays as an alias for a release, and the two books' and the host's
  `--help` with them. *Done 2026-11-10, by the user's decision*
  (`docs/decisions.md`, "A file says which application it belongs to, and
  the format is the file's"): `--multitrack` and `--roll`, `--session`
  gone with no alias; the file stays `.json` and its `metadata` names the
  application (`session::APPLICATION`, `{"application": "multitrack"}`),
  written by the crate and both clients, defaulted when absent and refused
  when it names another.

- ✅ **The roll's examples do not explain the application** *(the user,
  2026-11-10, the same pass)*. Reading the Python client's examples of the
  notes editor, it is not clear how the roll works as an application, nor
  how the panels of its graphical elements (the events panel, the display
  panel, the lane tabs) relate to the menu that shows them. The examples
  are gone over, in both clients, so that each says what it shows and how
  a hand reaches it.

  Done 2026-11-11: the notes editor's example, in both clients, opens with
  the window part by part -- the menu bar and what each menu holds, the
  toolbar and its tools, the roll with its lane and the tabs over it, the
  events and display panels and the View entries that show them, the
  status band -- then what a press does under each tool, and `pencil`
  takes a tool from the script. What had gone stale went with it: the OSC
  markers are shown and not written, the toolbar holds the tools rather
  than Split, Join and Quantize.

- ✅ **The roll's default gestures are not defined, and its tools are not
  shown** *(the user, 2026-11-10, the same pass)*. How to create a note is
  not clear, and the most common ways of doing it are not there; a click on
  a note does not select it. The table of `docs/app-behavior.md` ("The
  roll's verbs, case by case") says what each verb does in each case, but
  not what a press, a drag or a double click does by default. Wanted: the
  default action of each gesture, the common ways of entering notes, a
  click that selects, and **an icon per editing mode** -- pencil, eraser,
  selection, stretch, split -- as the score editor's tools already are
  (`clausters_apps::score::tools`), with how the field's editors lay these
  out looked up before choosing.

  Done 2026-11-11, after the field's editors: a pointer is the default
  tool, beside a pencil, an eraser, scissors and a glue or join, each an
  icon in the editor's own toolbar and a key. Five tools, chosen by the keys
  1 to 5, the toolbar's icons and the Edit menu's Tool, and by a client's
  `tool`: the pointer (a click selects the note it is on, a drag moves or
  resizes it, a drag over empty grid sweeps, a double click there makes a
  note), the pencil (a press on empty grid makes a note, the drag its
  length), the eraser, the scissors (the note clicked cut there) and the
  stretch (the selection scaled in time from its first onset). The
  modifiers stay every tool's (Ctrl adds or erases, Alt or Shift and a
  click toggle a note in the selection, Shift and a vertical drag is the
  velocity), and the join stays `J`. `docs/app-behavior.md` holds the table
  of each gesture under each tool. Found on the way: a note made by a press
  was reported at the press, and the owner's correction, its notes in time
  order, left the drag resizing another note; it is reported at the
  release now.

- ✅ **The roll's lane tabs are not seen under the lane** *(the user,
  2026-11-10, the same pass)*. The tabs that choose which curve the lane
  shows (`X39`) sit at the foot of the window, where they are missed. They
  go above the lane.

  Done 2026-11-11: the roll draws them itself, a row right over the lane
  (`lane_tabs`, the `choice` element's tabs picture reused), and a press
  asks its owner for the lane by name; the window composes no tabs widget.

- ✅ **A curve added while the display panel is up has no switch until the
  panel is shown again** *(left by `X43`, 2026-11-10)*. A lane's switch is
  one of sixteen slots composed when the panel is shown, so a curve added
  with it open gets its switch at the next showing.

  Done 2026-11-11: the notes editor keeps the lanes the panel was composed
  for, and whenever they move while it is up (a hand, a step of the
  history, a script) the window is drawn again, so the switch comes with
  the curve (`NotesEditor::panel_stale`).

- ✅ **The roll shows the velocities of one channel only in notation mode**
  *(left by `X39`, 2026-11-10)*. In MIDI mode the velocity lane shows every
  channel's notes, since the roll chooses no MIDI channel yet: what is open
  is how the roll chooses one, and the lane follows it.

  The velocity lane is not a controller: it is each note-on's own velocity,
  a bar per note, so it is per note in MIDI 1.0 as in every format. What
  it lacks is the notation mode's filter, where a voice is edited and the
  others are drawn under a veil and not taken.

  **Decided 2026-11-11: the MIDI mode edits one channel or all of them, as
  the notation mode edits one voice.**
  - The choice is the window's, like the voice edited: recorded nowhere,
    flipping it is no entry of the history, and two rolls over one
    sequence may edit different channels. *All channels* is the default
    and is today's roll.
  - It is chosen from the Edit menu's channel entries (*All channels*,
    *Channel 1* to *Channel 16*), one verb each, refused with why where it
    does not apply.
  - With one channel edited, a note of another channel is drawn under the
    same veil as another voice's and a press does not take it; a
    selection, a selection by data and the velocity lane are among that
    channel's notes; a note drawn or pasted lands on it; a channel's curve
    added (CC 1, CC 11, bend, pressure) goes on it; and the lane tabs list
    that channel's curves and those of every channel.
  - With all channels, a channel's curve keeps going on the first selected
    note's channel (the first channel with none selected), and a note drawn
    lands on channel 1.
  - Under MPE a member channel is one note's, so a channel is not chosen:
    the choice is refused with why and the roll edits the zone whole. In
    the notation mode it is refused too, since there the voice is chosen.
  - The rule lives in `clausters-editing` beside `Editing::voice` (the
    same `dimmed` list the host already reads), so the host and both
    clients gain no new drawing, only the verbs.

  Done 2026-11-11: `Editing::channel` and `Editing::takes` in
  `clausters-editing`, the `channel_all`, `channel_1` ... `channel_16`
  choices under the Edit menu's Channel, `NotesEditor.channel` in both
  clients, and the host's veil drawn in either mode.

- ✅ **A script's verb does not wait for the window's edit** *(found
  2026-11-11, running the notes editor's example)*. `editor.split()` asks
  the window and returns before the edit lands, so the example's `rework()`
  -- split, then select by pitch -- selects one note where the split left
  two, unless something waits between them; stepped through cell by cell
  it works. Open: whether a verb that edits answers once its edit is in
  (as `select` does), or the client offers a wait for the window's
  answers.
  *Seen in CI too, 2026-11-12:* the notes editor's test
  (`test_a_verb_is_asked_of_the_window_and_its_actions_read`) read the
  sequence right after `join` and failed in four of eight runs, on `main`
  and on `restructure`. The test now waits for each verb's edit, as the
  pedal's test already did; the question above is still open.
  **Fixed 2026-11-15**: a verb that edits answers once its edit is in, as
  `select` does, in both clients and with nothing added to the protocol. A
  verb, a hand and a key are followed by a `/gui_query` of the window,
  which the host takes after them, on an application's window once the
  application answered the step, and which arrives after the `/gui_event`
  the step sent back; Python returns then and TypeScript resolves
  (`WindowVerbs` in Python, `Editor` and `HostedEditor` in the web client,
  whose verbs answer promises now, `setRuler` among them). The notes
  editor's test reads the sequence right after `join`, `unjoin` and the
  transpositions, with no wait of its own; `docs/gui-protocol.md` and
  `docs/bindings.md` say so.

- ✅ **The roll's File menu has no file section when a client holds its
  sequence** *(found by the user, 2026-11-22; fixed 2026-11-23)*. The rule
  that a window's file verbs are its document's and not its holder's was
  already the multitrack's and the score's (a page over a sequence is the
  one without them); the roll had not taken it. `chrome::entries` gave the
  roll New, Open... and Close File only where it was its sequence's only
  holder, and its `no_file` refused the verbs whenever a client held it.
  The menu and the window's actions now take `files` beside `saves`, the
  roll's `view` (a multitrack's box, or a roll opened beside another
  window) is the one case with no file of its own, as the score's `over`
  is, and a client's roll hands its sequence back on New, Open... or Close
  File as a multitrack does, saving nothing. Both clients' roll handlers
  gain `new_file`, `open_file` and `close_file`, the score's verbs, which the
  roll's door already answered. Checked by
  `every_application_s_file_menu_starts_alike` (the roll a client holds
  beside the multitrack's), `a_client_s_roll_has_new_open_and_close_file_and_a_view_none`
  and, through the host, `a_client_s_roll_hands_its_sequence_back_on_new`.

- ✅ **The spectrogram's settings read as two panels** *(found by the
  user, 2026-11-22; fixed 2026-11-23)*. `audio::settings` built Analysis
  and Display as two framed sections of a spaced column, each with its own
  title strip, so they looked like two panels. The column stands joined
  (`panels::Spacing::Joined`): the sections lose their frames and the room
  between them, and each section's bar is the line that parts it from the
  one above, so the settings read as one panel of two sections. The rule is
  the panels' and not the spectrogram's: every application panel of
  several sections stands joined, so the roll's inspector (Selection,
  Events) and its display panel took the same look, and the score's
  palettes, a column of palettes each its own, stay apart. Checked by
  `the_settings_are_one_panel_of_two_sections` and a headless capture of
  the audio editor with its settings shown.

- ✅ **The pager's tabs name the applications by their short names** *(the
  user, 2026-11-22; fixed 2026-11-23)*. The pages read Multitrack, Notes
  and Main for the multitrack, the roll and the code editor, the names the
  rest of the code uses for them. They now read **Code**, **Roll**,
  **Score**, **Audio** and **Tracks**. `chrome::App::page` was both the
  page's name and the `remember` key the host keeps a window's size under,
  so the two are now apart: `App::page` is the short name and
  `App::remember` the application's kind, which stays what it was, so the
  sizes the host remembered before the rename are still read (the score
  keeps `Score` for both). The code editor names the page its panes are on
  `Code` through the dock's `page_rename`, once the dock answers its
  first arrangement, rather than the host's `FIRST_PAGE` changing for
  every dock. A second window still takes a number (`Tracks 2`), and the
  window titles are not pages and did not change. Checked by
  `a_page_is_the_short_name_and_the_size_key_the_kind`,
  `the_post_window_s_page_is_named_code` and a headless run of the code
  editor with the multitrack open.

- ✅ **An application's file dialog had none of the storage's tools** *(found
  by the user, 2026-11-23; fixed 2026-11-23)*. The File menus had been made
  one, but only the code editor's dialog could make a folder, rename,
  delete, upload and download, each carried out by the editor's platform;
  in a page an application's document made with New could not be taken to
  the disk nor a file brought from it, and nothing freed the page's
  storage. The tools are now every file dialog's, decided once in
  `forms::storage` and carried out by the host's chooser (its `change`
  prop: the disk natively, OPFS and the browser's picker and download in a
  page), which says how much of a page's storage is used. Every Open form
  has the name field, and the chooser reports its selection even when its
  value is bound to that field. Recorded in `docs/decisions/apps.md` ("A
  file dialog manages the storage it shows, and the chooser carries the
  change out"); checked by `forms::storage`'s and `forms`' tests,
  `a_chooser_carries_a_change_out_says_how_it_went_and_lists_again`, the
  code editor's dialog tests and the editor page's e2e in Chrome and
  Firefox (upload and download in Chrome).

- ✅ **A client's `locate` moves the audio editor's cursor but not its
  window's** *(found 2026-11-26, measuring a paste in the page)*.
  `AudioTransport.locate` (both clients) reaches the door's `locate`, which
  sets the file's position cursor and answers the frame, and tells the window
  nothing: the window keeps drawing the cursor where it was, and a paste from
  the keyboard goes in there, while the editor's binding names the new
  position. The door's `span` sets the selection the same way. Either call
  should leave the window drawing what the editor holds, as a click does.

  *Fixed 2026-11-27.* The coordinator's `locate` sent the window a
  `cursor` effect the host had no case for, and its `span` a `band` that
  set the selection alone, so the window drew neither. Both now send the
  editor's own band corrections (the cursor and the selection, to every
  view of the take), the ones a history step already sends; the host's
  `band` case is gone. Checking it showed a second fault under it: a
  `/gui_set` carrying the cursor and an empty selection applied the
  cursor first, and the empty selection then gave up the view a keyboard
  paste is addressed to. The cursor is applied after the selection now.
  Checked by `a_script_s_locate_and_span_are_drawn_by_the_window` (the
  coordinator) and `a_script_s_locate_and_span_move_the_window_s_cursor_and_band`
  (the host, the group's cursor and the paste's addressee).

- ✅ **A roll reads its marks' symbols from the score's palettes** *(found
  2026-11-12, measuring the crate's modules by reference)*.
  `notes::Symbols` asks `score::palettes::symbol` for the codepoint and the
  text of an articulation, an ornament or a dynamic, so the notes editor,
  which the score editor is opened over, names the score. It is the one
  exception of `crates/clausters-checks/tests/apps_layers.rs`. The table of
  marks belongs below both, and the palettes would read it from there.

  *Fixed 2026-11-28 (`G59`).* The table of marks is `crate::marks`, in
  the components' layer: each mark's name, the text it reads as, its SMuFL
  codepoint and its tip. The palettes keep their order and their own
  entries (an arpeggio, a glissando, a "none") and read every mark's text,
  symbol and tip from the table by name; a roll's `Symbols` reads
  `marks::symbol`. The palettes' column, names and codes were compared
  before and after and are the same; `symbol` no longer answers for the
  arpeggio and glissando entries, which are palette entries and not marks,
  and which a roll never draws. The layers check lists no exception.

- ✅ **Every multitrack and the script play on transport 0** *(found
  2026-12-01, reading how one engine serves a host's applications)*.
  `MULTITRACK_TRANSPORT` is 0, and each session binds its governed and
  followed groups and its lanes to it. A transport governs one group, so a
  second session open rebinds it to its own, a play in one moves the
  other, and a script's stop of transport 0 on the same engine stops the
  multitrack. Read in the code, not reproduced. How many transports
  sessions may take is Future directions, "What holds a transport".
  **Fixed 2026-12-01**: the multitrack's playback holds its transport as
  the other playbacks do (`pass::Held`), taken from the applications'
  share as its window opens, kept when the window opens another file, and
  given back with its marks cleared when the window closes; the host
  binds the window's play cursor to it. `MULTITRACK_TRANSPORT` and the op
  that bound a group to transport 0 are gone, and `Instance::reconcile`
  is told the transport.

- ✅ **A window takes a transport when it opens, whether it plays or
  not** *(found 2026-12-01)*. An audio editor window, a roll and a score
  page each allocate one at opening from the applications' half of the
  engine's 64, so about 31 open windows exhaust them: the audio editor
  refuses to open, a roll opens and says it cannot be played, a page opens
  silent. Waits on Future directions, "What holds a transport".
  **Closed 2026-12-01 as the design**: the user decided a window holds its
  transport from its opening (Future directions, "What holds a transport"),
  since about 31 application windows open at once is not a case to design
  for and the server's transports are a resource it allocates at boot.

- ✅ **After a panic the applications stay silent** *(found 2026-12-01,
  reading how one engine serves a host's applications; checked the same
  day on a headless host)*. Ctrl+. in the editor calls `panic` on every
  open session (`clausters/_editor.py`), and `Server.panic` silences the
  server whole: transports stopped, queue cleared, every node freed from
  the root. **That stays as it is** (the user, 2026-12-01): a panic
  silences every server the client uses, as sclang's `CmdPeriod` does,
  and the applications' engine is one of them; splitting it by share
  would make every server's use a case of its own. What is wrong is the
  way back. With a multitrack and an audio editor playing on the engine
  and a session on it calling `panic`, every synth went (the groups
  stay) and nothing made them again: stopped and played again, both
  windows said they played and the multitrack's meters read 0. Each
  playback still holds the handles of nodes that are gone, so a sync
  sets ports on nothing and a play rolls an empty tree. An application
  has to see that what it made was freed and make it again, by the next
  play at the latest.
  **Fixed 2026-12-01**: the server hands the application a client's free
  (the groups at the top of the tree it reached) and a client's roll or
  stop of a transport, and records the groups an application binds, so a
  client's stop reaches the engine; each playback's medium says whether it
  lost a node, and the editing context clears a lost playback, keeping its
  transport, and makes it again on its turn (`Editing::recover`). Checked on
  a headless host: after a script's `panic` both windows stop, and a play
  sounds again (the multitrack's meters and the audio editor's at 0.5). The
  decision is `docs/decisions/apps.md`, "A client's free is handed to the
  application, which makes again what it lost".

- ✅ **A panic stops only the first 16 transports of a server with more**
  *(found 2026-12-01, checking the entry above)*. `Server.panic` stops
  the transports `options.transports` counts, the default 16 when it says
  none. A Python session on the applications' engine (64 transports) is
  never sized from it: `Session._on_engine` makes its `Server` without the
  `reconcile` that `boot` and `attach` do, so its options keep the
  defaults (they match the engine's buses, nodes and buffers, not its
  transports or event buses). So the applications' transports, from 32
  on, keep rolling through a panic, and a multitrack went on saying it
  played with nothing under it. The web client reconciles in `boot` and
  `attach`; whether its session on a host's engine passes through either
  is to be checked with the fix.
  **Fixed 2026-12-01**: `Session._on_engine` reconciles its `Server` with
  the engine, so its panic stops all 64 transports. The web client's
  session on a host's engine goes through `boot` or `attach`, which
  reconcile already.

- ✅ **A roll's transposition from a script answers true and moves nothing**
  *(found 2026-12-01, checking the change notices headless)*. Over a
  sequence of two notes opened with `edit`, both notes selected with
  `roll.select(...)`, `roll.step_up()` and `roll.octave_up()` answer true
  and the notes keep their pitch, in MIDI 1.0 and in a sequence that states
  no spec, with this host and with the one built on 2026-11-30; a page's
  note written through its keys moves as it should. Whether the verb
  reaches the notes editor, or reaches it with a selection it does not
  read, is what to look at first.
  **Fixed 2026-12-01**: it was every verb of a script, not the
  transposition: `edit` opens the view alone, with no chrome, and a window
  composed with no chrome named no `main` view, so `/gui_verb` (and a key,
  with nothing focused) went to the owner as the window's verb, which the
  roll's owner does nothing with; `select_all` did nothing either. The
  view a window's verbs address is now named by every application's window,
  with its chrome or bare (`chrome::address`), and `docs/app-behavior.md`
  keeps the rule.

- ✅ **A wrap on a block's edge can play a block of silence nobody counts**
  *(found 2026-10-28, closing the playback tests' entry)*. With every core
  busy, `a_loop_moved_while_it_plays_is_crossfaded` once heard the take
  step at the wrap (frame 14528, the first of block 227, after the
  position jumped in block 226) and step again a block later (14592), with
  the engine's starve meter at zero: a block of silence right after a wrap
  on a block's edge while the loop's end was being dragged, which no run
  counted. Seen once in some thirty runs of the suite under full load and
  not in twenty more; what the reader holds at that wrap is the question
  (a ring that read the old loop's end, refilled as a locate would be).
  Not reproduced on 2026-10-30 in 104 more runs of the test alone, 40 idle
  and 64 with every core busy; still waits for a failure's output.
  **Fixed 2026-12-02**: the block after a wrap read as a locate. A
  reader notes where the transport stands after its block (`continues`)
  and treats a block that starts anywhere else as a jump; after a wrap
  the position is the loop's start, not that frame, so a loop change
  noticed in that block found the reader "not playing on", threw the
  ring away with nothing kept and played silence until the refill
  landed, uncounted, since a locate's silence is not a shortage. With a
  wrap mid-block the remainder is a few frames; with a wrap on a block's
  edge and the drag's next move in the block after it, the whole block.
  The reader now also notes the loop's start when its block ended on the
  loop's end, and a block starting there plays on. Reproduced
  deterministically by `a_loop_moved_just_after_a_wrap_on_a_blocks_edge_is_crossfaded`.

- ✅ **A playback test of the application's engine hung in CI** *(found
  2026-11-12, run 43176962053, job `cargo test (synth-only)`)*.
  `the_loop_switch_turned_while_it_plays_is_not_heard`
  (`crates/clausters-app-engine/tests/playback.rs`) ran for 70 minutes and
  was cancelled; the same tree passed every other run, and 160 local runs
  under load did not hang. The test's only unbounded wait is
  `AppEngine::fill_readers`, which waited for a reader turn with no bound,
  so a reader that had stopped or panicked would hold it forever. Fixed
  around it the same day: a reader says when it ends, panic included, and
  is not waited for after; a live reader that does not rest in a minute
  panics with a message; the two loop-switch tests no longer write the
  same file at once (both used `app-engine-switch-<pid>.wav` in parallel,
  and one removed it while the other ran). What is open is the cause: the
  next failure prints it.
  **Fixed 2026-12-02**: the reader panicked. The run that hung read a
  take whose file the parallel test was rewriting under the same name:
  the take's part was cut over a file of 24000 frames, the file read
  then was shorter, and `PartSpan::source_span` clamped the end of a
  span past the source's end and not its start, so the reader's
  `end - first` overflowed and the thread died; a reader that died was
  then waited for forever. The span past the source's end is now empty,
  as its doc said. Reproduced by running the loop-switch test while a
  thread rewrites, shortens and removes its file: the reader panicked on
  every run before the fix, and on none after (the test fails then, on
  the samples it hears, as it should).

- ✅ **A new session's first Save or track failed once in the eye pass** *(found by
  the user, 2026-10-31, in the multitrack's session steps)*. Right after a session
  was saved and closed from the close form, File > New, a track added and File >
  Save did not do what they do; it did not happen again. Walked by script, the
  window's version, the file and the Save as form all come out right, so what the
  hand did differently is open, and the symptom is what to write down next time.
  **Closed 2026-12-02 without a cause found.** Walked at the editing
  context with the versions the window is told, as a host's gestures
  carry them, both ways the steps read -- File > New answered with the
  close form's Save, and Close file answered so and then File > New --
  the save lands, the window holds a new session with no file, a track
  the hand adds is an edit, and Save brings up Save as. Nothing in the
  path differs from what the eye pass did, and the description named no
  symptom; the steps are kept by
  `a_new_sessions_first_save_after_a_close_form_save_asks_where`, and a
  failure seen again is a new entry with what the window showed.

- ✅ **A def a client sent does not sound in an application's engine**
  *(found 2026-10-31, moving the roll to the host)*. A note names its def, and
  an application's engine has its own: a sequence whose `instrument` is a def
  sent to the client's server plays silence in its roll, as a box of notes in
  the multitrack already did. Decided 2026-12-04: the engine reads the def
  store, the project's and the user's, which is `X49` ("The project: a work
  folder").
  **Fixed 2026-12-04**: the engine restores the defs of the host's project and
  of the user's as a server does, and a play looks the names of its lanes up
  again as it starts. What was wrong is that it was the one engine of the
  machine that opened no store.

- ✅ **A page's applications play no Faust def** *(named 2026-12-04, with the
  projects of a page)*. The applications' build of the host has no `faust`
  feature, so the engine they hold, which is the editor page's engine too,
  skips the Faust records of a project and says so, and refuses a `/def_send
  faust`. A page's own engine plays them: its compiler is libfaust built for the
  browser and its DSP a module of its own, both reached through the worklet's
  script (`crates/clausters-server/src/faust/compiler_web.rs`,
  `clients/web/src/engine/faust-link.ts`). The applications' engine is processed in a
  worklet over shared memory, and what serves it is a thread of the host's, so
  the compile and the instances have two other places to be. The shape is the
  same `CompileRequest` answered by that thread's worker, with the module it
  makes instantiated in the worklet over the host's memory.
  **Fixed 2026-12-04**: the build has both families, its engine compiles with the
  page's compiler, and each of its two threads links a def before it calls it
  (`docs/decisions.md`, "An engine on several threads links a Faust def in each
  of them"). Running the page's Faust acceptance on that engine found two more
  differences with the native one, a server's default transports and no taps,
  fixed in the same place, where the engine is opened.

- ✅ **A save does not see that the file changed on disk** *(found 2026-12-04,
  reading every place that writes a file)*. The audio editor keeps how its file
  was on disk and checks it when its window comes back
  (`Command::CheckDisk`); the multitrack, the roll, the score editor and the
  code editor do not, so a file another program wrote since it was opened is
  saved over with no word. Each already writes through one save
  (`crate::file`, `save_document`, the code editor's `write`): what it was
  when read is kept there, checked before the store, and a difference asks
  whether to write over it or to read it again, as the audio editor asks.
  **Fixed 2026-12-05**: every editor keeps its file as it was read or written
  (`clausters_apps::on_disk`; the code editor keeps its text), says a change
  when its window comes back, and asks before a Save writes over a file another
  program changed (`closing::OVER`: Save as, Cancel, Save over it); a script's
  save with no path is refused with the reason. What was wrong is that the
  check was the audio editor's own (`Command::CheckDisk`, a round trip through
  the client for the stamps), so no other editor had one to call; it was
  replaced by the shared one, and the client's stamps went with it.

- ✅ **A MIDI file saved by the roll loses what the roll does not read**
  *(found 2026-12-04, with the one above)*. `clausters_midi::read_smf` merges
  the tracks and leaves out SysEx and every meta event but the tempo, so a file
  of another program opened in the roll and saved over comes back as one track
  with no names, time signatures, markers or lyrics. The rule a score already
  has (`kinds::saved_over`) goes by the extension and cannot tell: the read
  says what it left out, and a file that held more than the sequence is not the
  one Save writes over, or what was left out is kept and written back, which is
  the question to settle.
  **Fixed 2026-12-05**: a sequence saved over the MIDI file it was read from is
  merged into it (`clausters_midi::merge`, `notes::file::write_over`): what
  changed is changed in the file's bytes, and its tracks and everything else
  stay. The merge is read back and used only when it reads as the sequence;
  where it cannot be, the question says what would be lost. Both clients'
  `EventSequence.save` merge the same way over the file they opened, and a
  multitrack's sequence that cannot be merged goes to `sequences/`. A WAV's
  chunks beside its samples are named in the audio editor's question too.
- ✅ **A text file in no language of the session is highlighted as one**
  *(2026-12-06, the user, opening a `.md`)*. Every tab of the code editor
  is given the session's language whatever its file is (the code
  element's `language`, set from `Language::code` when the tab is made),
  so a Markdown file, a `.toml` or a `.txt` is coloured as Python, or as
  JavaScript in a page. The element already has a plain mode
  (`Language::Plain`). **What is wanted:** a tab's language is its file's,
  by the extension its platform's language names (`platform::Language`'s
  `types`), and any other file is plain text: no colours, and none of
  what only a program has (completions, a call's note, a card asked of
  the session, a block run). A new file not yet saved is in the session's
  language, and a Save As that changes the extension changes it.
  **Fixed 2026-12-06:** a tab's file is in the session's language when its
  extension is the first kind of `platform::Language::types` (`.py` and
  `.pyw` natively, `.mjs` and `.js` in a page) or it has no path yet; any
  other is given `plain` (`File::in_language` in the editor's `app`), and
  a Save As that moves it across sets the element's `language` again.
  Nothing of plain text is run, Ctrl+Enter saying so in the post window,
  and the completions, the call's note and the cards are not asked of the
  session. The rule is the editor's and not the element's: a `code`
  element a script makes with no language still evaluates.
- ✅ **The code editor's File menu: recent projects, and projects before
  saving** *(2026-12-06, the user)*. The projects opened are in the host's
  recent list (`X53`) and no entry lists them: File needs *Open Recent
  Project*, beside *Open Project...*, listing them as *Open Recent* lists
  files. And the project's entries come after Save and Save As because
  `chrome::file_menu` puts a window's own groups after the saves; the
  opening of a project goes before the saving, with the opening of files,
  which the shared menu has to give a place for rather than the editor
  ordering its own. There is no *Save Project*: a project is a folder, and
  what it holds is files, each saved by its own Save; what the editor
  remembers of it (its open files, the dock) is kept with no command.
  **Fixed 2026-12-06.** The host's recent list marks the folders it has
  been in as projects (`Recent::set_project`, as the host goes to one),
  and a menu entry with `"recent": "projects"` lists them as an Open
  Recent lists files, a pick reporting `open_recent_project` and the
  folder (both clients' `entry` take it). The shared File menu has a
  place for what else a window opens, `File::opens`, after the files'
  opening and before the saving: the editor puts Open Project, Open
  Recent Project, New Project and Close Project there.
- ✅ **What happens when a multitrack's `peaks/` is deleted while it is
  open** *(2026-12-06, asked by the user)*. Nobody has tried it. What
  reading says: a take's peaks are a file in the multitrack's `peaks/`
  (`multitrack::sources::peaks_for`), measured by a render that makes the
  folder again (`editing::multitrack_runs`) when the multitrack is opened
  and finds one missing; the host maps the file it draws from. So natively
  a picture already mapped may go on drawing from a file that is gone, a
  window opened after it or a view asking another level may find nothing,
  and in a page the storage keeps no such mapping. **What is wanted:** peaks
  are a cache, so one that is missing is measured again, at the pace of
  interaction, and is never an error, a blank box or a refusal; the folder
  is made again; and the same holds for the audio editor's peaks of an
  open file (`audio::editor::sources::peaks_for_opened`). First a test that
  deletes the folder under an open multitrack, natively and in a page, to
  say what happens now.
  **Fixed 2026-12-06, the multitrack.** The test said what happened:
  the host drew the take from its samples as soon as its peaks were gone
  (`host::disk::answer` holds unusable peaks as absent and looks at them
  again every few turns), natively and in a page alike, since the
  answerer is one and a gone file is an error from either storage; so
  nothing was blank or refused, but nothing measured the peaks again, and
  a take of hours stayed read from its samples for the session. Now the
  multitrack's window coming back to the front stats each take's peaks
  and measures the gone ones as an open does, the folder made again
  (`Editing::measure_gone_peaks`); the host folds them once they are
  whole. The audio editor's part is not this: its peaks of an open file
  are in its session's working folder, beside its renders, and is filed
  on its own.
- ✅ **Another project opened in a running editor keeps the code files
  open** *(2026-12-06, closing `X57`)*. Each project keeps the code
  editor's files, the one on screen and its arrangement, read as the
  editor starts in it; but a project opened while it runs (File > Open
  Project, Open Recent Project) closes only the applications' windows, and
  the code files of the project it left stay open and are kept from then
  on as the new project's. What is wanted is the turn the field makes:
  the files of the project left are kept as its entry and closed, asking
  about unsaved ones as a quit asks, and the entry of the project gone to
  opened with its arrangement.
  **Fixed 2026-12-06.** The editor goes to another project in two steps
  (`app::project`): before the host is asked, the dock's arrangement is
  read and the files, the one on screen and the arrangement are kept as
  the project left was left (`DockFor::Leave`, `leave_for`); once the host
  answers that it went, the files close as they are and the entry of the
  project gone to is read and opened (`read_entry`, the one read at the
  start, with its files opened whatever the start's preference says). The
  unsaved files are asked about by the host's one question over a change
  of project, which took only the applications' work: it now takes the
  documents the client that quits the application declared, since they go
  with the project too (`Host::would_lose`). The editor's book said the
  tabs stayed and now says what happens.
- ✅ **A file another program changed is told, and never read again**
  *(found 2026-12-06, asked by the user while deciding that a project is
  open in one program at a time)*. Every window looks at its files when it
  comes back (`on_disk::told`, the code editor's `look_back`) and a save
  over a changed one asks, but the window goes on showing what it read:
  a code file edited by another program, a take processed elsewhere or a
  score rewritten by a version control shows its old contents until it is
  closed and opened again, even in a window with no edit of its own. And
  a change is looked for only when the window comes back, so one made
  while it is in front (a script, a sync) is not seen until it is left
  and comes back. **What it takes:** what the field does, read in its
  manuals and not invented: a window with nothing unsaved reads the
  file again by itself (a code editor does), and one with unsaved work
  asks which to keep; whether a change is also looked for while the
  window is in front, and how often, at no cost at rest. One rule in
  `on_disk` for the five editors and the code editor, the document read
  as its open reads it and its kept view kept where the file still has
  room for it; what becomes of its history is part of what is read in the
  manuals.
  **Fixed 2026-12-06.** One rule, `on_disk::back`, decides what a window
  that comes back does of each file another program changed: one whose
  document has nothing unsaved is read again by the window's own open of
  it (`Converse::read_changed`; the audio editor closes the file and opens
  it again among its others), and said on the status bar; the first with
  unsaved work asks `Read the file again?` (`on_disk::CHANGED`: Read
  again, Save as..., Cancel) in each editor's forms
  (`Converse::ask_changed`); a window asking something else only says. The
  code editor follows it in `looked`, its reload one step of the code
  element's history (`read_again`), which an undo takes back. Nothing
  watches the disk while a window is in front (`docs/decisions/apps.md`,
  "A file another program changed is read again when the window comes
  back").
- ✅ **The applications have no manual, and the editor's book has three
  chapters** *(found 2026-12-06, closing G69; where it goes decided by
  the user)*. `crates/clausters-editor/docs` (the desktop's book, whose
  chapters its page's book shares) is a start, the editor and the Python
  session, and the five applications it opens (the audio editor, the
  multitrack, the notes, score and sequence editors) are described
  nowhere a user reads: what each shows, its gestures, menus and keys,
  and the verbs a script calls on it. Nor is what a window and a project
  keep (`docs/app-behavior.md`, "A window is found as it was left, and
  what is kept is declared"), nor what becomes of a file another program
  changed. **What it takes:** the editor's book becomes the manual of the
  editor and of each application, in one book, since the applications
  are driven from the editor's session by scripts as by hand. First how
  the editor works in general, in one chapter or several (its windows,
  projects and what they keep, files changed elsewhere, the
  documentation), then a part per application, its scripting included.
  The clients' books keep their API and link to it rather than restate
  it. It is the book the documentation viewer shows as "clausters-editor"
  and a book of its own, never a section of another: today it has no
  `book.toml`, `scripts/check-docs.sh` does not build it, and neither
  `AGENTS.md` nor the `documentation` skill counts it, so it gains all
  three and the rule of three books says four. The chapter on files
  changed elsewhere starts from `docs/app-behavior.md` and the decision
  "A file another program changed is read again when the window comes
  back" in `docs/decisions/apps.md`. **Where kept
  state is written today**, for that chapter to start from: the rule and
  its three layers in `docs/app-behavior.md`; the `remember` and `kept`
  props, the `kept` event and `/gui_keep` in `docs/gui-protocol.md`
  (`window.kept` in `docs/gui-props.md`); its row in
  `docs/architecture.md`; what the code editor keeps, and in which file,
  in its README; the clients' docstrings (`remember`, `kept`,
  `project_entry`, `keep_project_entry`); and the why in
  `docs/decisions/apps.md`, "A window is found as it was left, and what
  it keeps is declared", and "A project is open in one program at a
  time", with the G67-G69 track and X57 in the archived plans.
  **Done (2026-12-06):** `crates/clausters-editor/docs` is the manual, a
  book of its own (`book.toml`, `.readthedocs.yaml`, the `editor` leg of
  `scripts/check-docs.sh` and of the pre-commit hook), counted as the
  fourth book by `AGENTS.md`, the `documentation` skill, `README.md`,
  `BUILD.md` and `docs/contributing.md`. Its first part is the editor:
  the editor's chapter, the Python session, **Projects** (the tree,
  changing project, one program at a time, the three layers of what is
  kept and the files they are kept in) and **Files** (the File menu, the
  file dialog, saving, a file another program changed, where an
  application writes, what a drop takes). Its second part is the
  applications: what every one shares (menus and keys, the transport, the
  ruler, undo, the clipboard, and from a script `open_app`, `edit`, the
  handler's shared members, `app_windows`, `release`), then the audio
  editor, the multitrack, the notes editor, the score editor and curves,
  each with its window, gestures, menus, keys and a section on what a
  script does with it, the code in Python then JavaScript. The page's
  book lists the same shared chapters. There is no sequence editor: the
  notes editor edits sequences, and a curve's view is the fifth editor.
  The client books' document chapter links to the manual where each
  application is introduced, and the score editor's two sections on the
  hand (the page, the window's chrome) moved there, leaving the members
  a script calls.
- ✅ **The inspector's Analyze button falls below its scroll** *(2026-12-05,
  closing `X46`)*. In a window of 1000 by 560, once a file is chosen its
  File table fills the inspector's height and the Statistics part, with its
  button first, is reached only by scrolling the panel; Process > Analyze
  statistics is the way that is always in view. The panel is
  `inspector::panel`, two parts of `panels::parted` under the list. What
  is wanted: the button reachable whatever the File table holds -- in the
  panel's head, or the File part folded once a measure ran -- decided with
  how the list and the inspector share the column's height.
  **Fixed 2026-12-06:** the button is the panel's head, above the File
  part, so no File table pushes it out of view: `panels::parted` reads a
  part titled `""` as one with no heading, which makes a first one the
  head, and the button says *Analyze statistics*, as the Process menu
  does, now that it stands apart from the Statistics heading.
- ✅ **The audio editor's working folder deleted while it is open**
  *(2026-12-06, split from the multitrack's `peaks/` deleted, which was
  fixed)*. The audio editor keeps the peaks of an open file in its
  session's working folder (`host::workspace`, under the user's cache;
  `audio::editor::sources::peaks_for_opened`), beside the renders its
  edits wrote. The host draws a take whose peaks went from its samples,
  as it does for a multitrack, but nothing measures them again, and a
  folder deleted takes the renders with it, which are samples and no
  cache: the takes over them have nothing to read. **What is wanted:**
  first a test that deletes the folder under an open editor, to say
  what happens; the peaks measured again when the window comes back, as
  the multitrack's are (`Editing::measure_gone_peaks`), by a measure the
  editor's operations do not have yet; and what a take over a render
  that went says, decided once the test shows it.
  **Fixed 2026-12-06:** the test (`a_working_folder_deleted_under_the_window`,
  in the host) showed that the window coming back did nothing and that a
  save over the render that went raised the operating system's error.
  Now a window coming back asks its editor what went from the files it
  keeps (`Converse::came_back`, beside the rule that reads a changed file
  again): the audio editor measures the peaks of each file still there
  whose peaks went, through the same step an open measures with, the
  folder made again; a render the take reads is said once, and the list
  every render reads (`render_list`) refuses one found gone with
  `audio::editor::GONE`, so an undo past the edit gives a take that
  saves.

- ✅ **A copied box loses everything but where it is** *(2026-12-06, the
  user)*. The multitrack's copy is the host's: `Verb::Copy` in
  `host::elements::multitrack::hand` writes the boxes as the `clips` prop's
  JSON (`structures::clips::clips_json`: the name, the track, the offset,
  the length, the start in the source, the label and the source), so a
  paste makes a region with the multitrack's default fades and none of
  the box's own: its fades, its gain and its curves (`Region::automation`),
  its mute, its layer, the fields a newer writer added (`Region::extra`).
  **What is wanted:** a copy of boxes is the regions whole, so whatever a
  region gains later travels with it with no change to the copy. The
  document already has the shape, `clipboard::Content::Elements`, whose
  members are placed and recursive; the copy is asked of the owner, which
  holds the document, as the multitrack's other verbs are, and a paste
  gives each region a new identity and keeps everything else, its
  offsets kept as the block's shape is today. The host keeps only what is
  its own (where the block lands, the refusal of a block that does not
  fit).
  **Fixed 2026-12-07 (`X58`):** the copy and the paste are the owner's.
  The element reports `"copy"`/`"cut"` with the boxes' names and
  `"paste"` with where the block lands; the editor puts the regions whole
  on the clipboard as a kind of their own (`Content::Regions`, since
  `Elements` is the general tree's), each source with the file it is, and
  `clausters_document::multitrack::copy::paste` gives each region and
  curve a new id, keeps everything else, and in another multitrack reads
  the same file there or refuses naming it.

- ✅ **A box read by the phase vocoder is noisy at its start and its end**
  *(the user, 2026-12-10, by ear on the stretch example, after the
  real-time tier moved to the vocoder; pitch and stretch otherwise sound
  right)*. Heard at both edges of a stretched or transposed box, in real
  time. Not yet measured. Likely causes, to check in this order: the
  source starts and ends abruptly and the vocoder's 85 ms windows smear
  each edge (the onset reset catches a rise, nothing catches the fall into
  the silence past the source's end, whose phases are integrated across
  it); the windows past the end read silence the reader then sums under
  the region's fade; the start a reader locates to begins from a phase
  reset a few windows early, which a box's first frame always is. A
  measure first: the stretch example's phrase through `PlacedRead`, the
  energy outside the tone's band in the first and last 100 ms, for both
  variants and WSOLA.
  **Fixed 2026-12-10.** Measured on the example's phrase, nothing showed
  at a stretch of 1.5: the noise needs a far one, three to four times.
  Stretched 3.81 times, the first and last 160 ms came out 16 to 40 dB
  under the tone where the middle was 95 under it, in both variants, and
  neither onsets nor the reading (chunks, restarts, the fed ring, the
  device's pace) had any part in it. The cause was the first one listed:
  a window across the file's start or end sees the cut's broad spectrum,
  and a stretch analyses the cut in `ratio` times as many windows
  (`size / 2` input frames, 163 ms of output at 3.81). The vocoder now
  analyses no window across what its input holds (`Input::extent`, the
  region's source unless it loops): one that would analyses the nearest
  window inside it, and the region's edge cuts the sound where the file
  did. Both edges now measure 95 to 111 dB under the tone, as a tape
  does; `a_far_stretch_keeps_a_file_s_edges_clean` holds it, and reads 18
  dB under the tone without the change.

- ✅ **WSOLA reads a file's last frames across its end** *(2026-12-10,
  measured while fixing the vocoder's edges)*. A box that reaches its
  file's end, stretched 3.81 times and read by WSOLA, has energy above
  1.2 kHz 32 dB under its tone over its last 60 ms, where the same box
  read as a tape has 105 dB under it: the grains near the end read the
  silence past the file and the cut into it. The vocoder's rule is the
  one to follow (no window across what the file holds, `Input::extent`);
  for grains it means where a grain is taken from, not a window.
  **Fixed 2026-12-10.** The 32 dB at the end was partly the measure's (a
  1023-tap high-pass saw the box's own final cut ring back), but measured
  frame by frame (a fourth difference over every 2 ms) on a glide cut
  mid-wave at both ends, stretched 3.81 times, WSOLA's first 250 ms came
  out 27 dB under the tone where its middle was 85 under it: the grains
  whose slide or length reached before the file's first frame carried its
  cut. As the vocoder's windows, a grain is now never taken across what
  its source holds (`Grains::within`, set by a region that does not
  loop): one that would is taken from the nearest place wholly inside,
  and slides from there. Both edges measure as its middle;
  `a_far_stretch_keeps_a_file_s_edges_clean` holds every reading's edges
  to its middle, and reads WSOLA's start 27 dB under the tone without the
  change.

- ✅ **A script cannot show a box's processes in the effects panel**
  *(2026-12-09, landing `X65`)*. The panel's chain chooser offers a held
  box's *processes*, and the window takes `{"processes": id}` as a chain's
  owner, but neither client names that owner: `show_effects` and the
  effects verbs take the master, a track or a region, so a script sets a
  box's processes with `process` and cannot show or edit that chain as the
  hand does. The example over the render leaves choosing it to the hand.
  **Fixed 2026-12-10.** `show_effects(region, processes=True)` in Python
  and `showEffects(region, { processes: true })` on the web name the
  owner the panel's chooser offers (`{"processes": id}`), and refuse
  anything but a region; the render example pair shows the box's
  processes after its freeze, and the manual's table says it. Only the
  show takes the owner: a region's processes are set by a render, and
  the edit verbs refuse them.

- ✅ **A hand adds no curve over an effect's control** *(2026-12-07,
  landing `X62`)*. A curve over `fx/<id>` is heard and a script adds one,
  but the menu over the tracks offers a curve over each strip control
  only (Add Volume Curve ...); the effect's controls should be offered
  there, from the catalog's description of them.
  **Fixed 2026-12-10.** The editor, which holds the catalog, gives the
  multitrack element `fx_ports`, a row per editable control of each
  track's and box's effects with the value its curve starts at (the
  effect's, else the def's); the host's menu offers *Add <effect>
  <control> Curve* beside the strip's ports until a curve drives it
  (`targets` now names an effect curve `fx/<id>/<control>`), and the pick
  asks `curve owner fx/<id>/<control> value`. The document's one door,
  `add_curve`, takes that port and the value, so the hand and the handle
  make the same curve. Tested at the door, the host's menu and its
  message; the manual, the protocol and the effects example pair say it.

- ✅ **The effects panel reads the catalog when it opens** *(2026-12-07,
  landing `X62`)*. A def sent while the panel is shown is not listed until
  it is shown again; the engine's store saying it changed (its tree
  revision does, for nodes) would let it follow.
  **Fixed 2026-12-10.** The engine stamps its defs (`def_stamp`, each
  def's name and identity summed, so no counter has to be kept at the
  fifteen places the tables change), and the application's turn, while
  an effects' or a processes' panel is shown, reads the catalog again
  when the stamp moved and draws those windows again
  (`Editing::follow_defs`). A def sent, sent again or removed is listed
  at once, in the multitrack's panel and the audio editor's alike;
  nothing is read while no panel is shown.

- ✅ **A box does not draw its channel matrix** *(2026-12-07, landing
  `X61`)*. A swapped, mono or polarity-inverted box sounds as its matrix
  says and is drawn with its take's channels as recorded, since the picture
  is the take's view over its peaks. **What is wanted:** the box's view
  composes the matrix in its routing form (a swap, a channel alone), as the
  design of `O42` asks, and says a gain form it cannot draw.
  **Fixed 2026-12-10.** The document's `Matrix::routing` gives a matrix's
  routing form (a gains matrix that is a routing included), and the
  multitrack's `routes` prop states it per box: the take channel each of
  the box's rows draws, or `mix`. The box's view hands the route to the
  frame, which reads it once (`routed`, for the traces and the textures
  alike): a swap crosses the rows, a channel alone is one row, a silent
  row is drawn empty. A matrix that mixes is drawn as recorded and the
  box's label says `(mix)`.

- ✅ **The text inside a reversed box is mirrored** *(2026-12-07, landing
  `X61`; design decided with the user 2026-12-10)*. A box read backwards
  mirrors every layer of its picture at once, after drawing them, and the
  glyphs a layer draws (a measure's captions, a loudness read-out) are
  turned with them. **The design:** the mirror belongs to each layer, not
  to the picture. The layers that *display* the take (its samples, its
  spectrogram, a measure's trace) are the source read backwards and are
  mirrored; the layers that *annotate* it (text, instants, values, regions,
  images) are placed on the axis and are never mirrored -- they are the
  same kind of thing as a box's automation, which the multitrack already
  draws outside the mirror, in the box's own time. A first fix moved each
  text as a block inside the mesh's mirror and was reverted the same day:
  it patched the mesh rather than the owner of the rule.
  **Fixed 2026-12-10.** The frame mirrors layer by layer
  (`display_layer`: each display layer drawn forwards under the mirror of
  its clip, then turned), and what a layer wrote over itself became an
  annotation drawn after the layers, never turned: the trace answers the
  loudest inter-sample over it marked and writes no figure
  (`trace::over_caption` writes it, for the frame, a plot and a meter
  alike), and the loudness group's LU ruler and numbers are
  `loudness::annotate`, apart from its curve. The spectrogram's texture
  keeps turning by its own framing.

- ✅ **A folder does not collapse in the view** *(2026-12-08, landing
  `X63`)*. A folder holds its children for edits and routes them, but the
  tracks stay drawn. The projection cannot leave them out: a row the
  multitrack's report does not name is a track deleted (`picture::
  read_rows`). **What is wanted:** the host's multitrack hides a row a
  folder folds, and reports it as it is.
  **Fixed 2026-12-10.** The fold is the window's state, not the
  document's (as a channel folded is), held by the application
  (`folded`) and drawn by the host. The projection states the
  containment (`folders`, each track with the folder that holds it) and
  the window the folders it folds (`folded`); the host leaves a track a
  folded folder holds, at any depth, out of the stack (no row, its boxes
  and curves drawn nowhere) and still reports it in `"tracks"`, so a fold
  deletes nothing. A folder's header has the fold toggle, which reports
  `"fold" <folder>`; the window's `fold` verb (Track > Fold or unfold the
  folders, every folder; a script names one) and both clients'
  `MultitrackEditor.fold` and `folded` reach the same state.

- ✅ **A meter reads after the fader only** *(2026-12-08, landing `X63`)*.
  The design asks for a meter on either side of the fader; the track's
  meter reads `post`. A choice per strip, the meter's slot reading `mix`,
  is what is missing.
  **Fixed 2026-12-10.** A track's graph has a meter slot at each tap
  (`mixer::meter_slot`: `meters` after the fader, `meters.mix` and
  `meters.src` before it and before the effects), each with ports of
  its own (`mixer::meter_port`). The track's `meter_tap` says which
  (after the fader unless set); the plan names the slot and the
  playback moves the two meters there over the same run when it
  changes. The strip's choice under its meter sets it, as the window's
  `set_meter_tap` verb and both clients' `MultitrackEditor.set_meter_tap`
  and `Track.meter_tap` do. The master's meter reads after its fader.

- ✅ **The master's width is not chosen in the window** *(2026-12-08,
  landing `X63`)*. A multitrack's `channels` plays up to eight channels and
  downmixes where it must, but nothing in the window sets it, and the
  application's engine is booted at its own width: choosing it means the
  engine reconfigured and rebooted.
  **Fixed 2026-12-10**, the window's half. The document's `SetChannels`
  edit sets the multitrack's `channels` (one to eight, refused past
  them, its inverse the width it had). The master's strip has the width
  choice (Mono, Stereo, 3.0, Quad, 5.0, 5.1, 7 channels, 7.1), the
  window the `set_master_width` verb, and both clients
  `MultitrackEditor.set_master_width` and a settable
  `Multitrack.channels`. A playback whose master changes width frees
  what it made and makes it again over the wider graph (`Instance`
  keeps the graph it made), so the change is heard at once. The engine's
  half, a master wider than the device, is its own entry: "A master
  wider than the device is heard only as far as the device goes".

- ✅ **A group shares no height, lanes, sends or inserts** *(2026-12-08,
  landing `X64`)*. A link set's edit attribute is the selection and its mix
  attributes are gain, pan, mute and solo; the design also lists a track's
  height and lanes shown, its sends and its insert parameters, each one
  more `EditLink` or `MixLink` and its carry.
  **Fixed 2026-12-10**, all but the lanes shown, which wait for the take
  lanes to be rows of the timeline and are written into that entry. A
  link set shares its rows' height (`EditLink::Height`: the window's, so
  the projection states the sets as `heights` and the host resizes every
  track of a group with the one a hand resized), its sends
  (`MixLink::Sends`: a send's level, by its ratio when relative, and its
  mute, onto the members' sends to the same bus) and its inserts'
  parameters (`MixLink::Inserts`: a control set onto the effect at the
  same place of each member's chain, of the same def). Both mix
  attributes are `propagate`'s carry, and a chain set on a linked track
  is stated as the tracks (`links::restated`, in `apply` and in the
  history's inverse), so one entry carries it and one undo puts every
  chain back; a quick link does the same in the window. The groups'
  rows have the three toggles, and both clients' `LinkSet` the `height`
  field and the two mix names.
- ✅ **The mixer scrolls away with the panel under the multitrack**
  *(2026-12-10, the user)*. The mixer, the routing and the other
  sections under the timeline sit in one panel whose contents scroll, so
  the strips can be scrolled out of sight and are not seen whole.
  **What is wanted:** the mixer is a fixed section, always shown at its
  whole height and scrolled horizontally, on the left; the routing and
  the other options are sections added to its right. The master is the
  first strip, on the left, and the other strips follow it as they do
  now; neither the master nor its panel can be dragged about in two
  dimensions. The sections beside it are read badly too: the routing
  view is a stack of check boxes and nothing on it says what is routed
  where, and the groups' buttons say nothing of what they do and may not
  work as they should, so both are redrawn as the mixer is.
  **Fixed 2026-12-10.** What was wrong: the panel was a plane 300 pixels
  tall that panned both ways, half a viewport past its content, with the
  mixer's strips, the routing and the groups stacked in one section; the
  routing grid declared its columns but no grid flow, so the host stacked
  every heading, name and cell in one column; and the groups' switches
  were a long row, each labelled, with nothing lining them up. The panel
  is now a strip that pans along x only and is as tall as its sections
  (`panels::band`): the host gives a plane that pans one way the other
  axis of what it flows, natural and floor, so it is never cut short and
  the window's minimum holds it, and with no divider above it the tracks
  give way. The sections stand side by side: the Mixer, the master's strip
  first; the Routing, a grid of the tracks against the master and the
  buses, each named over its column, with what a lit cell means; and the
  Groups, a table of what a group may share named once over its column,
  a row of switches per group. The switches were checked by clicking them
  in a headless window: each sets what its column names, and a fader
  moved on a member moves the others while Gain is on.
- ✅ **One press on a groups button makes five groups** *(2026-12-10,
  a live review with the user)*. In the multitrack's mixer, one press on
  "Group the held tracks" made five groups of the same two tracks (named
  Group 35, 38, 41, 44 and 47), and one press on "VCA over the held
  tracks" five VCAs; the press was played once, by script, to a window
  nobody else touched. Also: a group is named by a number that is not
  its rank (35, 38, ... rather than 1, 2, ...), and **Remove** on a VCA's
  row leaves its track behind as an ordinary audio track, with regions,
  sends and a fader.
  **Fixed 2026-12-10.** What was wrong: the host reports a button five
  times for one press (its value up and down, `press`, `release`,
  `click`), and the multitrack's panels acted on every report but the
  value down: the groups' buttons, the Arrange panel's (four snapshots
  for one Take), the effects panel's and a strip's chain button. The
  rule the score's tools and the sources panel already kept, that a
  panel's command is the click, is now one function of the panels'
  component (`panels::clicked`), and every panel's button reads it; the
  tests press a button as the host reports it (`Fixture::click`). A group
  made by hand is named as a track is, `Group N` by the first number
  free, and one that a file named nothing is called by its rank. A VCA
  removed takes its track, and leaves no other set holding it. Checked
  in a window: one press made one group, one VCA, and Remove took the
  VCA's strip away.
- ✅ **An edit loses where the panels were** *(2026-12-10, a live review
  with the user)*. Any edit (a group made or removed, a snapshot taken)
  puts the mixer's strip back at its start, scrolled to the master. In
  the column right of the tracks, with Inspector and Effects folded and
  Arrange open, a press on Take unfolds every section and scrolls the
  column to its top, so the control just pressed is out of sight; it
  happens with any control there. The mixer's own section folds, which
  has no use, and folded it changes the panel's height, so the tracks
  above jump. **What is wanted:** a panel keeps its sections' folds, its
  scroll and its height across every edit; the mixer does not fold.
  **Fixed 2026-12-10.** What was wrong: an edit has the application
  compose its window again, and the host's reconcile carried only the
  views' windows and selections across; a section's fold and a plane's
  scroll were taken from the new tree, which states every section's
  first fold and no scroll. Those widgets already remember their state
  by name, which a window's close keeps and its next definition lays
  back; the reconcile now lays it back on a redefinition too, matched by
  the name, since the panels' sections and strips have no id. The mixer's
  own section is a titled frame that does not fold (`panels::titled`).
  Checked in a window: with Inspector and Effects folded and the mixer
  scrolled, two Takes left both folded, the column and the strip where
  they were, and one snapshot each.
- ✅ **The mixer's text is cut short, and its band sized wrong**
  *(2026-12-10, a live review with the user)*. Cut with an ellipsis: a
  fader's value under it (`...`, `1...`), the master's loudness meter's
  label (`LU...`), the groups' buttons ("Group the held trac...", "VCA
  over the held t..."), the routing's caption, a send's pre/post choice
  (`Pos...`) and a group's name in its table. A send's block makes its
  strip, and with it the whole band, taller, so the last track's row is
  cut and nothing shows how to reach it. About 40 pixels stay empty under
  the strips, and the Routing section is far wider than its grid with
  one column.
  **Fixed 2026-12-10.** What was wrong, three things in the host and one
  in the panel. A plane that flows its children measured them at unit
  scale and drew them at the window's: a caption's width and a snapped
  margin do not grow in proportion, so at 1.25 every section came out
  short of what it asked, cut its captions and let the last strip spill
  over the next section; such a plane now measures and lays out its row
  or column at the scale it draws. A vertical slider was as wide as its
  grip, though it writes its value under it (`0.36` read `...`); it is as
  wide as its read-out. A knob and a choice measured their caption in the
  regular weight and drew it in the medium one (`To Grou...`). And the
  groups' buttons and a send's level and tap shared their rows equally;
  those rows are packed. **Decided with the user:** the mixer, the routing
  and the groups are tabs of the panel, one page at a time over a stack
  as tall as its tallest page, since side by side they read as one panel;
  the routing grid and the groups' table stand at their own width. The
  space under the strips is the panel's margin and its scroll bar's lane.
  A track pushed under the panel is reached by scrolling the tracks, which
  "A track's header is not the track's handle" takes. Checked in a window
  over a real session at its own scale: every caption and value whole,
  the last strip inside its page, the tabs turning the page without
  moving the tracks, a group made and the Groups tab kept across it.
- ✅ **The routing and the buses read wrong** *(2026-12-10, a live review
  with the user)*. "New group" in a strip's "Add a send..." list makes a
  bus named "Group 1", while the Groups section beside it means a link
  between tracks. The list's prompt ("Add a send...") is offered as a
  ticked choice of its own list. A bus's strip shows at its top a choice
  named after the bus, with nothing saying what it is, where a track's
  strip shows Regions. The routing grid offers a bus's cell to itself,
  shows a VCA as a row (with a cell lit), though a VCA carries no audio,
  and lights a track's output and its send the same way.
  **Fixed 2026-12-10.** What was wrong: the mixer called a bus and the
  track it feeds a group, in its menu, its verb (`new_group`) and the
  names it gave (`Group 1`), beside the Groups that link tracks; a send
  was added from a choice whose first option was its own prompt; a
  strip's input and output were bare names; and the routing grid built a
  cell for every destination, a bus's track to its own bus among them,
  and a row for a VCA with no cells under it. Now a bus is a bus: the
  verb is `new_bus` in both clients (`new_bus`, `newBus`), its entry
  "New bus" and its names `Bus N`. **Add a send...** is a button that
  opens a menu of a new bus and the buses there are. The input and the
  output say what they are (`In: regions`, `In: Bus 1`, `Out: Master`).
  The grid has no cell from a bus's track to its bus, no row for a VCA,
  and says on each lit cell how the track reaches it, `Out` or `Send`.
  Checked in a window: a send to a new bus from albanil's menu, the bus's
  strip reading `In: Bus 1`, and the grid's `Out` and `Send`.
- ✅ **A track's header is not the track's handle** *(2026-12-10, a live
  review with the user)*. **What is wanted:**
  - **Tracks are selected by their headers.** Grouping asked for boxes
    held on each track; a press on a header holds the track.
  - **The wheel over the headers scrolls them.** The headers are a
    vertical strip: the wheel with no modifier scrolls the tracks up and
    down. Today it zooms the tracks, and a track pushed under the mixer's
    panel (taller once a strip shows a send) cannot be reached.
  - **A track is moved by dragging its header** from an empty part of
    it, with no modifier. Nothing moves a track today, so a bus made
    later stays under the tracks it gathers.
  - **The header's knobs are the mixer's controls.** A fader or a pan
    moved in the mixer leaves the header's knob where it was; the two
    are one control and stand at one value, which recording automation
    from the window also needs.
  - **A control goes back to its default.** Every knob, fader or other
    control with a default goes back to it by the field's usual gesture,
    looked up in the field's manuals before it is chosen.
  **Fixed 2026-12-10.** What was wrong: a press on a header's free space
  only pointed at the track for a paste and told the owner nothing, so the
  verbs over tracks read the tracks of the boxes held; the wheel over the
  headers zoomed the time; nothing moved a track; a mixer edit corrected
  the mixer and not the tracks' rows, so the header's dial stayed where it
  was; and no control went back to a default. Now a plain press on a
  header's free space holds the track and lets go of the boxes, Ctrl adds
  or lets go of one, the host tells the owner (`tracks_marked`, at the
  press) and the owner's `held_tracks` reads them before the boxes'
  tracks; the window states the holds back when it is composed, so opening
  the mixer keeps them. A drag from the same space carries the track
  through the stack, one edit as it is let go. The plain wheel over the
  headers scrolls the tracks. A mixer edit corrects the tracks' rows. A
  `default` prop on `knob`, `slider` and `number` (and the builders'
  keyword, a def's control giving its own) is what a double click puts
  back, and the header's dials and the mixer's controls take the strip's
  table's (`docs/decisions/gui.md`, "A double click puts a control back at
  its default"). Checked in a window: two tracks held by headers grouped
  from the Groups tab, a fader moved in the mixer moving the header's dial,
  a pan reset by a double click, track 2 carried to the top and the move
  undone. A dial over an automated port still differs from its fader:
  "The mixer does not read the automation".
- ✅ **A held box can hardly be seen, and some cannot be held by Alt**
  *(2026-12-10, a live review with the user)*. A box with a colour of its
  own barely changes when held (a violet box goes from (85, 71, 135) to
  (101, 79, 129)), and a box drawn dark with a curve shows no change at
  all. Alt and a click did not add those dark boxes to the selection,
  where a plain click held them. To check: the time axis zoomed out
  (from 22 bars shown to 26) between a click on a box and an Alt-click on
  another; and a press on an option of an open list, played 10 ms after
  the pointer moved onto it, closed the list without choosing it.
  **Fixed 2026-12-10.** What was wrong: a held box was told apart only by
  its fill and a hairline edge, and the fill is what a color of its own,
  a long fade's veil and a take's picture cover, so a violet box changed
  by a few levels and a box under a long fade not at all. The dark boxes
  were held by Alt all along: nothing showed it. Now a held box is framed
  in the selection's edge, at twice a divider's width, over everything
  drawn in it (`track::draw_clip_held`). Checked in a window: two boxes
  under long fades and the violet one held by a click and Alt-clicks, each
  framed. The two left to check did not come back: the time axis kept its
  span between a click and an Alt-click, and an option of an open list
  pressed 10 ms after the pointer reached it was chosen.
- ✅ **Zoom to Fit does not fit** *(2026-12-10, a live review with the
  user)*. View, Zoom to Fit showed bars 1 to 41 where the boxes end near
  bar 19, half the width empty, and left the tracks as tall as they
  were, four of eight in view.
  **Fixed 2026-12-10.** What was wrong: every placement of a box's take
  registered the take's whole length under the multitrack's id, the same
  door a take's own view registers its extent through, so the axis
  became the longest source (164 s, then 261 s, over boxes that end at
  72 s), and Zoom to Fit fitted that; and nothing fitted the tracks. Now
  `Host::set_take_total` leaves an element that states its own extent
  (`content_span`) at it, and Zoom to Fit asks each view to fit its rows
  to the height it was last drawn in (`Element::fit_rows`, the
  multitrack's tracks between their floor and ceiling). Checked in a
  window with the mixer open: bars 1 to 19, the last box at the edge, the
  five tracks in the height left.
- ✅ **The status line shows the owner's tags** *(2026-12-10, a live
  review with the user)*. The line at the window's foot reads `menu
  open_recent <90 characters>`, `menu mixer_panel`, `value 1`, `focus 1`:
  the last gesture's tag as the owner hears it, which says nothing to
  whoever uses the window.
  **Fixed 2026-12-10.** What was wrong: the status line wrote every
  event's tag and a sketch of its payload. Now `status::Line::of_event`
  reads the event against the widget that sent it: a refusal as before, a
  verb by its entry's label or the verb table's, a button by its label, a
  choice by its option, a labeled control by its label and value; an
  element's payload, the focus, a press, a release and an unlabeled
  control leave no line. Checked in a window, a strip's mute read "M on"
  and its fader, with no label, said nothing: a control is now named by
  its `tip` before its label, and the mixer's controls carry tips (Mute,
  Level, Meter point, a routing cell's track and destination).
- ✅ **One parameter, one value in every view** *(2026-12-10, a live
  review with the user, who asked that a track's header dial, its
  automation lane and its mixer strip's control move together when they
  are one parameter; that the same hold for an effect's controls, moved
  from the effects panel, from a def's own interface, from a plugin's own
  editor or by the parameter's automation; that it be settled once, in
  the application; and that the design stay open to new holders, views
  and writers)*. What was found: a header dial over a port a curve drives
  read the curve itself, from its points, while the mixer's fader, pan
  and send level over the same port showed the track's own value and
  edited it, so the dial stood at the curve's 1 and the fader at 0.36,
  and a hand on the fader wrote a value the curve overrode.

  **The model.** A **parameter** is one port of one **object** of the
  document: a track's volume, pan and width, a send's level, the
  master's volume and pan, an effect's control in any chain (a track's,
  a box's, the master's), and whatever object gains ports later. It has
  one value, any number of **views** (a knob, a slider, a number, a
  header's dial, a curve in a lane, a control of a def's own interface,
  a plugin's own editor) and any number of **writers** (a hand on any
  view, a script's verb, a plugin's editor, its curve). Views and writers
  name the parameter, never each other, so a new one is a new row and
  nothing else changes.

  **One value.** A parameter no curve drives is the document's value:
  every view is composed from it, a change from any writer is one edit
  (a gesture's steps one entry), and the owner corrects every view that
  shows it. A parameter a curve drives is **its curve's bus**, what is
  heard: every view reads that bus (`reads` on a control, the same table
  for a header's dial), none computes the curve again, and the lane
  draws the curve's points with the play cursor over them.

  **One hold, in one vocabulary.** Every writer that is a gesture speaks
  `begin`, values, `end`: a host control's press, drag and `"release"`,
  a header dial's `port_hold`, a plugin editor's `/plugin_edit` `begin`,
  `parameter` and `end`. Over a parameter a curve drives, the hold goes
  **into the curve's node** (`mixer::CURVE_HELD`, `mixer::CURVE_VALUE`),
  so the bus carries the hand's value and every other view, the plugin
  among them, follows it; `end` gives the bus back to the curve where it
  is by then, and the track's write mode records what the hand did. A
  one-shot writer (a script's verb, a key, a paste) over a curve is
  refused with the reason, or edits the curve, never the value under it.

  **One table, in the application.** The multitrack editor keeps the
  parameters it shows, each with its object, its port, its range, taper
  and default (the port table's, `strip_port`, or the def's control),
  its value and the bus that reads it, filled as the meters are when the
  engine makes the curves; every composition (the headers, the strips,
  the effects panel, a def's own interface) asks it what to show, and
  every writer reaches it through one entry. The same range and taper
  make a value stand at one place on a knob and on a slider.

  **What is done in the first pass, and what is left:**
  1. ✅ The curve's node holds (`held`, `value`), and `Instance::hold`
     holds any curve through it, named by the document's id for it.
  2. ✅ `reads` on a knob, a slider and a number, with `"release"`; such
     a control takes no wheel, key or paste. Both clients' builders.
  3. ✅ The table (`multitrack::editor::parameters`, over
     `target::Parameter`), and in the header and the strips a track's
     volume and pan, a send's level and the master's volume and pan; a
     header's dial reads the bus and maps a value by a knob's rule.
  4. ✅ An effect's controls in the effects panel, through the same table
     and hold: the shared effects component is told by its holder how
     each control is reached (`effects::Reached`), and a slider or a
     number over a curve reads its bus, says *Curve* and reports a
     hand's hold (`Said::Held`). A def's interface is, for now, its
     generic editor, the controls `node_editor` makes, which is what the
     panel shows.
  5. ✅ A plugin's own editor (`/plugin_edit`, `begin`, `parameter`,
     `end`) as a writer and a view of the same parameters: the effects
     panel's **Plugin editor** and `open_effect_editor` open it, the
     application's engine listens to its own tag for what it moves, a
     gesture is one entry and over a curve it holds the curve's node.
  6. ✅ A hand's hold written by a track's write mode for a send's or an
     effect's parameter, as for the track's own ports: a pass is named by
     the parameter's target on the track (`automation_writing`), and a
     trim's offset is in the unit the trim is added in. A region's and the
     master's parameters have no mode, so a hand on them writes nothing.
  7. ✅ A list or a switch over a curve: it latches, as the field's
     switched controls do. A `toggle` and a `choice` take `reads`, and an
     effect's toggle and list, a strip's mute and a header's mute
     (`port_switch`) over a curve read its bus; a click while the
     transport rolls holds the curve there until the stop, written as a
     latch's steps where the track's mode writes, and one while it is
     stopped is refused with the reason (`docs/decisions/apps.md`, "A
     switch over a curve latches until the transport stops").
  **Fixed 2026-12-10.** What was wrong: every view of a parameter read
  its own copy of it, the header's dial the curve's points, the strip's
  fader and an effect's control the document's value under the curve,
  and a hand on one wrote where the others could not see it. Now every
  view of a parameter a curve drives reads the curve's bus, a hand holds
  it in the curve's node, a switch latches there until the transport
  stops, and a track's write mode records the hand on its own ports, its
  sends and its effects; a plugin's own editor is one more view and
  writer. A def's own interface (a bundle's GuiDef) as a view was left
  out by the user: no way to declare one for a def exists yet.

- ✅ **A master wider than the device is heard only as far as the
  device goes** *(2026-12-10, found closing "The master's width is not
  chosen in the window")*. The master writes its channels to the engine's
  outputs from the first, and the application's engine opens the
  machine's device at its default width, so a 5.1 master on a stereo
  device sounds its left and right and loses its centre, its LFE and its
  surrounds; a render writes all six. It asked whether the
  master's way out downmixes to the engine's outputs (the standard table
  the tracks' way into the master already uses, which makes the device's
  width a part of the multitrack's graph and of `mixer::defs_for`, a
  binding of the core's ABI), or the engine is opened again as wide as
  the master (an engine every open application and every client of the
  engine share, rebooted for one window), or both, the device's width
  chosen where the application chooses its device.
  **Fixed 2026-12-11, by folding down** (the field's answer: an output bus
  wider than its output path is folded down to it, the session's routing
  and the mix's width untouched). The playback is told the device's width
  (`MultitrackPlayback::set_outputs`, `HeldEngine::outputs`), and a master
  wider than it writes a bus of its own through its graph's `dest` ports,
  which a route by the standard table reads after the multitrack and
  writes to the outputs (`Instance::fold`). The master, its meters and a
  render keep every channel; the engine is not opened again. `defs_for`
  is unchanged. `docs/decisions/apps.md`, "A master wider than the device
  is folded down to it, and only what is heard".

- ✅ **The notes editor's handler cannot save** *(2026-12-07, the user)*.
  The roll's window has File > Save and Save As (`notes::editor`'s
  `FILE_VERBS`, written by `crate::file::save`), and the handler of both
  clients has `new_file`, `open_file` and `close_file` but no `save`: a
  script writes the sequence itself (`EventSequence.save`), which is not the
  window's save: the window's unsaved mark stays, and its Save goes on
  naming the file it had.
  **What is wanted:** `save(path=None)` on `NotesEditor` in both clients,
  asking the window's own verbs as the multitrack's and the score editor's
  `save` do, and the manual's page using it.
  **Fixed 2026-12-11.** `NotesEditor.save(path=None)` in both clients
  asks the roll's own Save, which the application already answered for a
  script (`roll_runs`); the manual's page and `docs/verbs.md` name it.
  Writing it found that a roll's second save over the same file blocked
  the host's application thread: `write_file` held the sequence and asked
  its format, which holds it again. That is fixed in the roll's
  `write_file`, its own commit.

- ✅ **The score editor selects by one id and answers with another**
  *(2026-12-07, the user)*. `ScoreEditor.selected` answers the model's item
  ids (`Score.sheet`'s), and `select` takes the page's element ids as the
  page reports them; nothing in either client turns an item id into an
  element id, so a script that found an item in the sheet, or read it from
  `selected`, cannot select it, and the verbs over the selection are out of
  its reach for any item it did not get from a hand. **What is wanted:**
  `select` takes what `selected` answers, the model's items, in both
  clients, the mapping between an element and its item staying the
  core's (`item_id`), so a selection read and a selection written are the
  same value.
  **Fixed 2026-12-11.** The door's `select` takes `items`, what
  `selected` answers: an item id selects the elements the page draws for
  it, through the editor's own `elements_of` (the mapping `item_id` reads
  the other way), and a string names what is no item (a slur, a
  dynamic), as a hand picks it. `select(items)` in both clients sends
  them; the tests, the page and the examples that spelled `n{id}`
  themselves pass the item.

- ✅ **A script cannot do to a take what a hand does** *(2026-12-07, the
  user)*. The audio editor's handler has the menus' verbs (cut, copy,
  paste, delete, mix, reverse, the gain curve) and none of the gestures
  that put samples in: the freehand stroke (`Alt` and a drag, the `draw`
  edit of `audio::editor::gestures`) and a sample moved (`Ctrl` and a drag,
  `sample`). Nor does it edit its list of parts: `parts` reads it, and a
  span of a file placed at a frame has no member, where the multitrack has
  `regions.add` and the roll `events.add`. Today the only way to a stroke is
  the handler's `drag`, in pixels, which is a test's tool. **What is
  wanted:** every action of the hand is a member of the handler, in both
  clients, and the gesture and the member ask the application for the same
  edit. **An action carries no samples where it can avoid it**: a stroke is
  the points the hand drew, rendered by the application as the gesture's
  are; a moved sample is a frame and a value; a span is named by its file
  and its range, as a part of the list already names one; samples a script
  computes reach the application through a file it reads, not over the
  wire.
  **Fixed 2026-12-11.** `draw(points, channel)`, `move_sample(frame,
  value, channel)` and `insert(segment, at)` on `AudioEditor` in both
  clients. Each asks the application, through its `act` door, for the
  gesture's own event addressed to the take's picture
  (`AudioEditor::script_gesture`), so it is prepared and landed by the
  operation the hand's is (`command_for`): a stroke and a sample are the
  `draw` and `sample` edits, an insert is a paste of a copy of segments
  naming the file and its span, read where it is. A stroke is its points:
  the samples between two are the ramp the host's stroke writes, moved
  out of the host into `clausters_editing::samples::ramp` so both draw by
  one rule (`samples::stroke` over a list of points). The insert's file
  is a `SoundFile` the script holds, whose header the client already
  read, as a copy on the clipboard carries it; samples a script computes
  go in through a file it writes.

- ✅ **A box can be placed on a track that plays no regions** *(2026-12-11,
  landing `X68`)*. A track fed by a bus plays no regions (`nodes::plan`
  plans none for it) and a folder that does not sum has no node, but a box
  dragged, pasted or imported onto either lands there and is silent, with
  nothing drawn to say so. **What is wanted:** one rule, a track that plays
  no regions takes no box, asked of the track's structure (its feed and
  whether it has a strip) by the host's landing and by the document's
  placing alike.
  *Fixed 2026-12-11:* one rule in the document, asked of the track's
  structure: `routing::plays_regions` (fed by its take lanes, no folder,
  no VCA's), checked where every edit applies by `routing::check_boxes`,
  beside the locks. A box moved, set on a lane or brought by a track list
  onto a track that plays none is refused with the track's name, and so
  is a track holding boxes made a bus track, a folder or a VCA, so no
  state an edit reaches holds a silent box and an undo walks back only
  through states that did not. Boxes a track held before the rule stay,
  and may be trimmed and removed. An import, a paste and a render land
  through the same door, so each is refused there with no check of its
  own. The host is told by the `boxless` prop (the tracks that play no
  regions): a dragged block stops on the nearest shift back that lands
  every box on a track that plays, and a carry over such a row marks
  nothing and is declined.
- ✅ **A gesture after a script's undo is refused as overtaken**
  *(2026-12-12, found checking the audio and notes editors' markers in a
  headless host)*. A script that edits through a verb and then steps the
  history (`editor.set_markers(...)` or `editor.set_envelope(...)`, then
  `editor.undo()`) leaves the host one version behind the owner: the
  next gesture of any of its windows -- `editor.cut()` on a selection,
  or a Ctrl+click on a roll opened afterwards -- names the old version,
  the conversation's floor has risen past it, and the edit is refused
  with "the data changed since this edit" while `cut()` still answers
  `True`; the one after it goes through. The ack the host settles shows
  it: the scripted edit's answer reaches it (its version), the step's
  never does, though `Editing::step` builds a correction for every
  member at the new version. A hand's undo in the window is not
  affected. **The question:** which path drops the step's answer when
  the step is a script's (the audio session's step tasks, or the
  application thread's `handle`, which tells a client but not the
  host's own windows of a version a non-hand ask moved), so that every
  window the host draws is told the version a step leaves, whoever asked
  for the step.
  *Fixed 2026-12-12*: the undo a script asks for is a `/gui_event` with
  no stamp, and a step answers with an acknowledgement and no
  correction of its own, which `conversation::answer` makes `Silent` at
  stamp zero, so the host was never told the version the step left; a
  window opened afterwards drew the host's one version too, and was
  refused the same way. The fix is in the one place that knows a
  version moved by an ask no hand made: the application thread's
  `handle` sends the host `FromApp::Moved`, and the host's outbox adopts
  the version without retiring anything (`Outbox::moved`). The rule
  that a script's edit is told to the windows had been kept path by
  path; this makes it hold for every ask, whatever its answer.

- ✅ **The inspector's level and pan are not views of a box's parameters**
  *(2026-12-14, reviewing the views of a parameter a curve drives)*. A box
  holds curves of its own (`Region::automation`, played on its clip's node),
  and one over its gain or its pan drives what is heard. The inspector
  (`multitrack::editor::regions_panel`) still shows the box's stored level
  and pan, and a number typed there edits a value the curve overrides, where
  every other view of a parameter a curve drives reads the curve's bus and a
  hand on it holds the parameter (`multitrack::editor::parameters`,
  `docs/app-behavior.md`). **To decide:** what a field in decibels shows over
  a bus that carries a gain (the reading converted, or the field saying
  "Curve" as an effect's control does), what it does over several boxes held
  where some have a curve and some not, and whether a typed value holds the
  parameter, as a hand on a fader does, or is refused.
  *Fixed 2026-12-14.* The inspector's level, pan and mute are views of the
  held box's strip ports (`regions_panel::curve_reach`). A box's pan is
  played on its clip, so over one box its field reads the curve's bus and a
  hand on it holds the parameter, as on any view; a box's level and mute are
  played in its take's reading (`nodes::plan_fed`), so their curves have no
  bus to read or hold, and a level in decibels could not show one of gain
  anyway. Such a field, and any field over several boxes of which one is
  under a curve, says `: curve` in its label, is disabled, and refuses a
  value with the reason; every one states `reads`, `null` where it reads
  none, so a curve deleted gives the field back.

- ✅ **A verb at the position cursor acts at zero when there is none**
  *(found 2026-12-14)*. `spot`, `trim_start`, `trim_end`, the three
  `align_*` and `snap_point` read `args.at`, then the cursor, then `0.0`,
  and a window opens with no cursor. Checked through the window's menu:
  a box at 4 s held and *Spot to the cursor* chosen with no cursor lands
  at 0 s, over the box already there, as one entry of the history; *Trim
  the end to the cursor* answers an ack and changes nothing. `actions`
  refuses none of them. The host's `Split` reads its cursor the same way
  (`input.cursor.unwrap_or`).
  *Fixed 2026-12-14.* What was wrong is the state, not the verbs: every
  multitrack and audio editor has a position cursor, at the start when a
  file opens, and these windows modelled "no cursor" as `None` while
  drawing one at the start. The multitrack's and the audio editor's cursor
  is a place now (`f64` seconds, `u64` frames), the start when a file
  opens or is let go, and so is the pass's view (`pass::View::cursor`),
  which the roll already gave one; the verbs read it as it stands. A first
  fix the same day refused the verbs and greyed them until a click placed
  a cursor, which modelled a state the field does not have; it was
  replaced before this entry was read again.

- ✅ **The hand's quantize is a second implementation, and moves a group
  apart** *(found 2026-12-14)*. *Quantize* (Q) is the host's: its
  `boxes::quantize` snaps each held box on its own and reports the boxes,
  while `clausters_document::multitrack::regions::quantize`, which moves a
  group whole by its earliest member's snap point, has no caller in the
  application. A group is held whole, so its members are snapped one by
  one: boxes at 0.3 s and 1.1 s on a grid of 1 s land at 0 s and 1 s, and
  the offset between them changes from 0.8 s to 1 s. The fix is the owner's
  verb over `regions::quantize`, with the host's key as one caller of it,
  as the other verbs over regions are.
  *Fixed 2026-12-14.* The host's multitrack hands `Q` to its owner as a
  `quantize` event and moves nothing; the owner's region verb runs
  `regions::quantize` over the grid through the tempo map
  (`TempoMap::snap_secs`), refusing with no grid or nothing off it, and
  `actions` greys it with no box held or no grid. `boxes::quantize` stays
  the roll's, which quantizes notes.

- ✅ **An edit of one value plans the whole multitrack again, every curve
  tabulated anew** *(2026-12-19, measuring the mixer's faders over a
  session with automation)*. After every edit the playback plans the
  multitrack whole (`MultitrackPlayback::sync_fed`, `nodes::plan_fed`):
  each curve is tabulated again, a value every `CURVE_STEP` frames over
  its whole span, and the reconcile compares the tables with what plays,
  to find that a fader's level is the one op that changed. Over eight
  tracks with a few curves it is 6.5 ms of a 9 ms edit in a native release
  build (3.4 ms planning, 3 ms reconciling), several times that in a page,
  and a fader's drag asks it at every step the application reaches.
  **The question:** a curve's table kept by what it is made from (its
  points, its origin, the rate), so a plan reuses it and the reconcile
  compares that rather than the table; or a value the plan already holds,
  changed, sent as its set without planning again. Either one in the
  playback, the one place the document meets what plays.
  **Done by `Y5`** of the GUI's Y track (`docs/history/plans/gui.md`): the
  first of the two, with an edit that says what it reaches, and the mixer's
  defs, which every edit made again too. A step of a level over eight tracks
  with four curves each went from 2.43 ms to 0.054 ms, native, in release.

- ✅ **A script's edit of one value reached the whole multitrack**
  *(2026-12-19, measuring a step of a level in a page)*. What a hand's edit
  reaches is all that is made and drawn again, and an edit a script makes
  through the handle (`Editing::multitrack_handle`) took none of it: every
  track's take was read again, the plan made whole and the window drawn anew.
  It lands now by what a verb's edit lands by
  (`MultitrackEditor::apply_by_script`, over the `shown` and `moved_since`
  that `landed` is over too), and the window is told the value's few props.

- ✅ **An edit of one note costs the whole sequence** *(2026-12-20, closing
  the gui plan's `Y12`)*. An edit of a multitrack costs the tracks it reaches;
  one of a sequence still costs all of it. Letting go of a note in a roll of
  50, 500 and 5000 takes 0.6, 5.4 and 71 ms, and its undo 2.5, 8.6 and 73
  (`the_time_a_note_let_go_of_takes`). What is whole: the inverse, the
  sequence as it was (`EventsIntent::Restore`); the window's correction, every
  list of the roll made and said (`notes::correction`); and a step, after
  which every window is drawn again (`editing::reached`, which knows the reach
  of a multitrack's edits alone). **The shape to follow** is the multitrack's:
  an inverse that names what it puts back, what an edit reaches declared on
  the intent and checked against making everything, and a step that says it.
  And a script's edit in an open window is two calls in both clients, `apply`
  and `record`, where a multitrack's is one recorded under its label.
  **Both a design error and slips of programming.** The design: a sequence had
  no way to say what an edit changed, so its inverse, its window and its step
  each said all of it. An edit's two directions are an amendment now
  (`events::amend`), a report of the roll names the notes it changed, a window
  is told the lists that differ from what it shows, a step goes to who shows
  and who plays the sequence, and a script's edit is one call in both clients,
  whose own copy of the rule of what a redo applies is gone; a block of a
  script's over an open window is told once and not at each edit. The slips:
  searches of a list inside a walk of it, in reading a report and in drawing
  joins; voices worked out for curves no note had; the sequence copied to be
  read, and the notes copied to be sent. In release, native, for 50, 500 and
  5000 notes: a note 0.51, 4.6 and 65.5 ms before and 0.28, 1.7 and 15.7
  after; its undo 2.1, 7.4 and 66.7 before and 0.25, 1.4 and 13.5 after. What
  puts it back is 175 bytes at any size.

- ✅ **Several boxes moved by a bar typed move by the same seconds**
  *(2026-12-23, exploring the applications without a screen)*. With the tempo
  changing along the multitrack, two boxes held and Relative on, typing the
  next bar in Position puts the first box on it and the others off the grid:
  each moves by the seconds the first one moved. Steps (scene
  `multitrack_tempo`): two boxes held on either side of a change of tempo,
  `key r`, a bar typed in Position. Cause: `fields::applied`
  (`src/fields.rs:97`) adds a difference in seconds, and `taken`
  (`src/multitrack/editor/regions_panel.rs:242`) calls it for a time as for a
  level. A design error: no document says what Relative means for a time under
  bars. Missing test: `src/multitrack/editor/tests.rs`, two boxes moved by a
  bar over a change of tempo. **The question:** whether a relative time
  written in bars moves each box by the same bars and beats, or by the same
  seconds, which keeps the boxes' distance in what is heard.
  **Closed 2026-12-23: it is the behaviour.** A bar is a reference over what
  was recorded and not its measure: a box lasts what it lasts in seconds, and
  several moved together keep the seconds between them, as a drag of several
  and a nudge already did. The rule is in `docs/app-behavior.md` ("Several
  things held are moved together").

- ✅ **A step of the time of several notes puts them all at one time**
  *(2026-12-23, exploring the applications without a screen)*. The roll's
  inspector says "varies" and its value is written on every note, so an
  arrow, the wheel or a drag of Time, Pitch or Velocity gathers a phrase on
  one point where the hand asked for a nudge. Steps (scene `notes`): `key a
  ctrl`, View > Events and inspector, an arrow of Time. Cause: `report`
  (`src/notes/panel.rs`) writes the value whatever made it, and the panel has
  no Relative as the multitrack's inspector does. A design error. Missing
  test: `src/notes/editor/tests.rs`, a step over several notes keeps what is
  between them. **The question:** whether the roll's inspector gets the
  multitrack's Relative, or a step is always relative and a figure typed
  always the value.
  **Fixed 2026-12-23.** It was no question: a field cannot show one note's
  value as if it were every one's. Where the notes held differ, the roll's
  inspector and the multitrack's show how far all of them are moved (`+0`),
  and they move by the same and stop together at the first one's limit; with
  *Relative* off, which the roll's has now, the field shows none and the
  value typed is every one's (`src/fields.rs`; `docs/decisions.md`, "A field
  over several things says how far they are moved").

- ✅ **An undo stops for good at a page's command that changed nothing**
  *(2026-12-23, exploring the applications without a screen)*. On a page over
  a sequence, a command that leaves the notes as they were (the same
  accidental twice, the value a note already has, a rest over a rest) is
  recorded, and undoing it answers "nothing here can put that edit back" every
  time, from either window: every edit before it is out of reach. Steps (scene
  `notes`): `window 1049789`, `click 424 181`, `click 439 57`, `click 439 57`,
  `key z ctrl`. Cause: `ScoreEditor::written_back` (`src/score/editor.rs:561`)
  makes a history entry without asking `change.applied`, as the roll does
  (`src/notes/editor.rs:765`); the undo then applies nothing and
  `src/editing.rs:1862` puts the history back where it was. A programming
  error. Missing test: `src/score/editor/tests.rs`, each of the three commands
  after an edit adds no entry and one undo gives back the edit.
  **Fixed 2026-12-23:** `ScoreEditor::written_back` answers no entry where the
  sequence is the same after the edit, as the roll does. The page keeps what it
  shows until its sequence changes.

- ✅ **Another view of a take puts its position cursor at 0, and a paste lands
  there** *(2026-12-23, exploring the applications without a screen)*. Showing
  both views or a panel, or choosing another unit of the ruler, draws the white cursor at the start while play goes
  on from where it was, and a paste goes in at 0. Steps (scene `audio`):
  `drag 610 200 710 200`, `key c ctrl`, `click 500 200`, `key b`, `wait 2`,
  `key v ctrl`. Cause: `src/samples.rs:159` always composes the window with
  the cursor at 0, and a definition sent again keeps the zoom and the
  selection but takes the cursor from it
  (`crates/clausters-gui/src/host/concerns/timeline.rs`, about 996). A
  programming error, against `docs/app-behavior.md` ("What the hand holds
  outlives a window composed again"). Missing tests: `concerns/timeline.rs`, a
  definition sent again keeps the cursor; and a paste after the view changes
  lands at it.
  **Fixed 2026-12-23:** the window states the editor's own position cursor
  (`samples::Window::cursor`), as the multitrack's does and as
  `docs/app-behavior.md` asks of an owner; the host's rule, that a definition
  says where the cursor is, is unchanged. Tested in `src/audio/editor.rs`, a
  window drawn again states it.

- ✅ **Undo and redo leave a file's markers on screen, and a save can write an
  undone one** *(2026-12-23, exploring the applications without a screen)*. In
  the audio editor an undone marker stays drawn, and after undoing a cut the
  markers stay where the cut pulled them. The next marker added writes the
  stale list back: `click 380 465 ctrl`, `key z ctrl`, `click 500 465 ctrl`
  and Save As (scene `audio`) give a file with both cue points. A redo is not
  shown either: a marker's time typed on its card, undone and redone leaves
  the ruler as the hand left it. Cause: the
  `props` verb of `src/audio/editor/door.rs` (about 480) states nothing for
  the time ruler, the host makes the window again from it after a step
  (`crates/clausters-gui/src/host/audio_app.rs:2298`), the step's own
  corrections, which do carry the markers, are dropped in
  `src/editing/coordinator/driver.rs:182`, and
  `src/audio/editor/markers.rs:86` takes the ruler's whole list from the next
  gesture. A programming error. The Python client restates through the same
  `props`, so it is to be checked with the fix. Missing tests:
  `src/audio/editor/tests.rs`, the ruler's `props` state the markers held; and
  in the host, add, undo and add leave one marker.
  **Fixed 2026-12-23:** the `props` verb answers the strip that shows the
  markers (the window's ruler, or the view that carries it) with the ones the
  take holds, which is what the host and the Python client both read after a
  step. Tested in `src/audio/editor/tests.rs` and, through the host's
  application, with a marker put down, undone, redone, undone and another put
  down.

- ✅ **Ctrl+D twice puts the second copy under the first** *(2026-12-23,
  exploring the applications without a screen)*. The original stays selected,
  so the second copy lands exactly on the first and only shows when one is
  dragged away. Steps (scene `multitrack_new`, with one sound imported):
  `click 268 210`, `key d ctrl`, `key d ctrl`. Cause:
  `src/multitrack/editor/region_verbs.rs:270` repeats the boxes held and
  nothing holds the new ones. A design error: no document says what is held
  afterwards. Missing test: the region verbs' tests, two duplicates of one box
  give three boxes at three starts. **Decided with the user, 2026-12-23:** the
  copy is what is held after a duplicate, so a second one follows on from it
  and the next verb acts on the copy.
  **Fixed 2026-12-23:** `regions::repeat` and `fill` answer the copies they
  made, and the window holds them after a duplicate, a repeat or a fill, and is
  told. A script that names its regions leaves the hand's hold as it is. Tested
  in `src/multitrack/editor/tests.rs`, two duplicates of one box are three
  boxes at three starts.

- ✅ **Cut cuts nothing in the multitrack or on the page** *(2026-12-23,
  exploring the applications without a screen)*. A box or a note stays,
  nothing is said and nothing reaches the clipboard, by the key, by the Edit
  menu and by the item's own menu; the roll cuts, since its element does it
  itself. Steps (scene `multitrack`): `click 610 215`, `key x ctrl`; on the
  page (scene `notes`), `window 1049789`, `click 363 201`, `key x ctrl`.
  Cause: `src/editing/exchange.rs:24` renames every application's `cut` to
  `copy_cut`, which only the audio editor reads; the multitrack
  (`src/multitrack/editor/gestures.rs:422`) and the score
  (`src/score/editor.rs:2525`) wait for `cut`. A programming error. Missing
  test: `crates/clausters-app-engine/tests/coordinator.rs`, a `cut` through
  `exchange_event` takes the contents out of a multitrack and of a score,
  fills the clipboard and leaves one entry; today's tests give `cut` straight
  to the editor and miss the rename.
  **Fixed 2026-12-23:** the rename to `copy_cut` is the audio coordinator's
  (`src/editing/coordinator/actions.rs`), whose cut waits for a copy to be
  rendered, and the clipboard's exchange hands every application the gesture it
  was sent. Tested in `src/editing/coordinator/tests.rs`, a cut prepared as the
  host prepares it, in a multitrack and in a score.

- ✅ **Undoing a paste leaves the track's width changed and the multitrack
  unsaved** *(2026-12-23, exploring the applications without a screen)*. A
  mono box pasted on an empty stereo track and undone leaves the track with
  one channel and the title with its `*`, with nothing more to undo: undo does
  not give back the multitrack that was opened. Steps (scene `multitrack`):
  `key r`, `click 400 335`, `key c ctrl`, `click 130 520`, `click 550 124`,
  `key v ctrl`, `key z ctrl`. Cause: `src/editing/multitrack_runs.rs:1365`
  writes `track.channels`, which is derived from what the track holds, into
  the document outside its history, and only while the track holds regions. A
  design error. Missing test:
  `crates/clausters-app-engine/tests/multitrack.rs`, that paste and its undo
  leave the multitrack equal to the one opened and unmodified.
  **Fixed 2026-12-23:** playing a multitrack writes nothing in it. The plan
  works out how wide a track plays from the takes it is fed
  (`nodes::plan_fed`), and a render is planned over a copy as wide as what it
  plays (`read::as_wide_as_played`); the document's width is the track's own,
  for when it plays nothing. A script's edit that has a strip made again on
  other buses has the window drawn again, as a hand's does. Tested in
  `crates/clausters-app-engine/tests/multitrack.rs`.

- ✅ **Insert After refuses the rest that completes a bar** *(2026-12-23,
  exploring the applications without a screen)*. With the rest that fills a
  bar selected on the page, Measures > Insert After says "select a note
  first", though the status line names its measure; a rest a hand wrote works.
  Steps (scene `notes`): `window 1049789`, `click 497 183`, `click 380 16`,
  `click 390 84`. Cause: that rest is the emitter's and has no id, so the
  scope is empty (`src/score/editor.rs:1796`) and `src/score/verbs.rs:606`
  refuses. A programming error. Missing test: `src/score/editor/tests.rs`,
  with such a rest selected the measure verbs act on its measure.
  **Fixed 2026-12-23:** a rest that completes a voice says its measure
  (`element_place`), and the verbs asked of measures read it beside the
  measures selected as themselves; an edit that renumbers the measures lets go
  of it as it does of those. Tested in `src/score/editor/tests.rs`.

- ✅ **A page over a sequence depends on the order of its edits** *(2026-12-23,
  exploring the applications without a screen)*. The same notes are written in
  two ways: a note a quarter of a beat late, on a page read in eighths, moves
  on the page when an unrelated note is edited on the roll after a sixteenth
  was typed in another bar, and undoing that edit does not bring the page back.
  Steps (scene `notes`): `window 1049576`, `drag 320 260 370 260`,
  `window 1049789`, `click 497 183`, `key n`, `key 3`, `key c`,
  `window 1049576`, `click 720 172`, `key Down`, `key z ctrl`. Cause: a value
  stated in one bar refines the grid of the other beats of its staff (`grids`,
  `crates/clausters-document/src/events/transcription.rs:292`), and
  `written_back` (`src/score/editor.rs:564`) keeps the page it edited instead
  of reading it again. A design error, against `docs/app-behavior.md` ("the
  page after the edit is the page read again"). Missing test:
  `read_again_is_the_same` (`src/score/editor/tests.rs`) over a sequence with a
  note off the page's grid. **Decided with the user, 2026-12-23:** the page is
  read again after each edit of its own, as `docs/app-behavior.md` says; that
  other bars may be written differently as one types is accepted.
  **Fixed 2026-12-23:** the page is read again after each of its own edits
  (`ScoreEditor::read_over`), and what only a page says is the sequence's, in
  its `notation` section: its rests as they are written, with what is hung on
  them (`clausters_document::events::rests`), and the signature and clefs an
  edit was written under. A stated value refines the beats of its own note and
  no other (`grids`), and an item that stands where one did keeps its number.
  Tested in `src/score/editor/tests.rs`, the whole page after each key against
  the page read again.

- ✅ **A successful edit says it was refused** *(2026-12-23, exploring the
  applications without a screen)*. "refused: the data changed since this edit"
  stands in red after an act that worked, in two cases. A sound imported into
  a saved multitrack (scene `multitrack_new`; import one, `key s ctrl` with a
  name, `key i ctrl+shift`, a file, and the options accepted): the button
  sends its value after its `click`
  (`crates/clausters-gui/src/host/elements/button.rs:386`), the click has made
  the import (`src/editing/multitrack_imports.rs:262`), and the value names
  the version before it. A redo that changes which tracks are held (scene
  `multitrack`: `click 237 16`, `click 257 52`, `key r`, `click 130 500`,
  `key z ctrl`, `key z ctrl+shift`): the marks are told after the key
  (`crates/clausters-gui/src/host/gestures/keys.rs:204`) with the version
  before it. Both end in `src/turn.rs:460`. A design error with one rule
  missing: what follows from one act is not judged against that act's own
  change, and a report of what is held is no edit. Missing tests: the import's
  test (`multitrack_operations/tests.rs`) goes on to the button's value, and
  `src/multitrack/editor/tests.rs` takes a `tracks_marked` that names an older
  version; neither refuses.
  **Fixed 2026-12-23:** a report of what the hand is doing (what is held, a
  button's press, release and value) names no data and is never stale
  (`Message::report`, set in `src/turn.rs`). Tested in
  `src/editing/multitrack_operations/tests.rs`, an import's button and the
  marks told against the version before it.

- ✅ **A track made below the window is not shown** *(2026-12-23, exploring the
  applications without a screen)*. With the window full of tracks, Track > Add
  Track and an import change nothing on screen: the track is there, under the
  edge, and nothing scrolls to it or says so. Steps (scene `multitrack_new`):
  `click 237 16`, `click 257 52`, five times. Cause: `add_track`
  (`src/multitrack/editor/mixer_panel.rs:1409`) and the import change only the
  tracks, and the rows scroll by hand alone. A design error: no rule says that
  what a verb makes is brought into view. Missing test: the multitrack
  element's (`crates/clausters-gui/src/host/elements/multitrack/tests.rs`), a
  track made outside the view is scrolled to.
  **Fixed 2026-12-23:** a `reveal` prop on the multitrack element brings tracks
  into view (`reveal_tracks` in `elements/multitrack/rows.rs`); the application
  states it for a track or a folder it made and for what an import places, and
  the element does it for a track added by hand. Holding what was made was
  tried and left out: a folder made after an import would then take the import
  in. The rule is in `docs/app-behavior.md`.

- ✅ **Another multitrack opened leaves the play cursor where the last one had
  it** *(2026-12-23, exploring the applications without a screen)*. After New,
  Open or Close File the orange cursor stays at the old place and the white
  one goes to the start; play begins at the start. Steps (scene
  `multitrack_new`, with one sound imported): `click 512 124`, `key n ctrl`.
  Cause: `change_file` (`src/editing/multitrack_runs.rs:390`) puts the
  position cursor at 0 and never cues the playback, as a locate does. A
  programming error, against `docs/app-behavior.md` (the play cursor follows
  the position cursor, whatever moved it). Missing test: the multitrack
  operations' tests, locate and then New, Close and Open leave the transport
  at 0.
  **Fixed 2026-12-23:** `change_file` cues the playback at the start. The roll
  and the score stop at the start already. Tested in
  `crates/clausters-app-engine/tests/multitrack.rs` over New, Open and Close
  File.

- ✅ **A gain curve refuses two points at one time** *(2026-12-23, exploring
  the applications without a screen)*. A point dragged past its neighbor stops
  at it and, let go, jumps back with "envelope times must increase and shapes
  must be 0 through 8". Steps (scene `audio`, with the gain envelope shown):
  `click 350 150 ctrl`, `drag 350 150 611 150`. Cause: the host holds the
  point at its neighbor's own time
  (`crates/clausters-gui/src/host/structures/points.rs:175`) and
  `src/audio/editor/envelope.rs:281` refuses equal times. A programming error,
  two rules for one curve; the host draws equal times as a jump, so accepting
  them is the one that agrees with the picture. Missing test:
  `src/audio/editor/tests.rs`, a curve with two points at one time is taken.
  **Fixed 2026-12-23:** `set_envelope` refuses only times that decrease, and
  both clients' docs say so.

- ✅ **A process acts on the whole take when nothing is selected** *(2026-12-23,
  exploring the applications without a screen)*.
  `crates/clausters-editor/docs/audio.md` says so of Process > Reverse, which
  the program disables and refuses (`src/audio/editor/actions.rs`, about 115,
  and `src/audio/editor/gestures.rs:571`); Process > Apply processes does it,
  by the manual and by the code (`process`, `src/audio/editor/process.rs`).
  Steps (scene `audio`): `click 245 16`. **Decided with the user, 2026-12-23:**
  no process is applied to what was not selected; for the whole take, it is
  selected first. So Reverse is right and its sentence in the manual is wrong,
  and Apply processes is a design error: it is disabled with nothing selected,
  as Reverse is, and a script's `process()` is refused the same way, in both
  clients. Their chapters (`audio.md`, `audio-script.md`) change with it. The
  gain curve is read as not being one of these, since it is drawn over the
  whole take and changes nothing where it is at unity. Missing tests:
  `src/audio/editor/tests.rs`, Reverse and Apply processes with no selection
  are disabled, and refused to a script.
  **Fixed 2026-12-23:** `process` is refused with nothing selected and its
  action says so, as Reverse's does; the manual, both clients' docs and the
  example of the mixdown select the take first.

- ✅ **A double click on the take does not select all of it** *(2026-12-23, asked
  for by the user)*. Edit > Select all is the only way, and a process needs a
  selection. A double click on the waveform or on the spectrogram selects the
  whole take, across every channel, by the verb the menu calls (`select_all`);
  one on a marker's tag goes on opening its card. The gestures' table of
  `crates/clausters-editor/docs/audio.md` gains its row. Missing test: a double
  click over the take in each view leaves the selection that Select all leaves.
  **Fixed 2026-12-23:** the release of a double click off the ruler does what
  Select all does (`release_inner`, `src/host/gestures/drag.rs`), over a take
  in any view. Tested in `gestures/tests/pane.rs`.

- ✅ **Paste is offered with nothing to paste** *(2026-12-23, exploring the
  applications without a screen)*. In a multitrack just opened, with an empty
  clipboard, Edit > Paste is enabled, where `docs/app-behavior.md` disables
  what cannot be done now. Steps (scene `multitrack`): `click 60 16`. Cause:
  the host's `paste_fits` (`crates/clausters-gui/src/host/actions.rs:123`)
  runs only for a paste target, samples being the only kind there is, and the
  multitrack's `actions` (`src/multitrack/editor/picture.rs`) names none. A
  programming error. Missing test: the host's actions tests, Paste is disabled
  in a multitrack while the clipboard is empty or holds something else.
  **Fixed 2026-12-23:** the multitrack, the roll and the page say what a paste
  of theirs takes (`PasteTarget::Regions`, `Notes` and `Score`), and the action
  and the view the paste lands in ask one rule (`host::actions::unfit`). The
  roll and the page had the same fault, and the roll ignored a paste of
  anything else in silence.

- ✅ **A copy made by Duplicate is held by the application and not by its
  window** *(2026-12-23, exploring the overview without a screen)*. The copy has no frame and Delete does nothing, though the
  status line says "Delete", until the copy is clicked; a second Duplicate does
  go on from it. Steps (scene `multitrack_long`): `click 250 240`,
  `key d ctrl`, `key Delete`. Cause: `hold_boxes`
  (`src/multitrack/editor/region_verbs.rs`, about 236) states `selected` with
  the new ids in the first answer, the boxes come in the second (`settle`,
  `src/editing/multitrack_runs.rs`, about 1250), and the host drops the names
  it has no box for. A programming error; Repeat and Fill the range share the
  code. Missing test: `src/multitrack/editor/tests.rs`, `selected` is stated
  with the boxes that carry those ids or after them.
  **Fixed 2026-12-24:** `settle` states the copies held with the picture that
  has them, and the first answer no longer names them (`holds_made`).

- ✅ **After a split the application holds only the first half** *(2026-12-23, exploring the overview without a screen)*. Both
  halves are framed, but Duplicate copies the first one, over the second, and
  Mute mutes only it. Steps (scene `multitrack_long`): `drag 997 100 200 100`,
  `click 326 340`, `click 326 525`, `key e`, `key d ctrl`. Cause: the host
  names the new half itself and reports it held by that name, `marked`
  (`src/multitrack/editor/regions_panel.rs`, about 504) drops a name that is no
  number, and nothing tells the application once `settle` gives the half its
  id. A design error, two copies of what is held with no step that joins them
  after a rename, and the same root as the entry before: `settle` states what
  is held. Missing test: `src/multitrack/editor/tests.rs`, a box the host named
  is reported held, and after `settle` the editor holds both ids. The
  inspector shows it too: with it open, the fields hold the first half's values
  and not `+0`. **The roll has the same fault** *(2026-12-23, exploring the
  grid)*: a note drawn with the pencil is selected, and the inspector stays
  empty until it is clicked. The note has no id when the hand lets go, and what
  is held is told at the end of a gesture (`tell_marks`,
  `src/host/gestures/effects.rs` of the GUI host) and never after the answer
  that names it. Steps (scene `notes`): `click 100 16`, `click 186 404`,
  `key 2`, `drag 540 262 590 262`. Missing test:
  `src/notes/editor/tests.rs`, the panel follows a note that was drawn.
  **Fixed 2026-12-24**, in the host and not in `settle`, one step for the
  multitrack and the roll: a set that states a list again leaves what the hand
  made marked under its owner's name, and the marks are told again after it
  (`Element::names_marks`, `src/host/set.rs`). The application keeps no table of
  the host's names.

- ✅ **Split loses the second piece of a box of notes** *(2026-12-24, exploring
  fades and tuplets together)*. **Loses work**; one undo brings it back, and
  nothing says that it is needed. Steps (scene `multitrack`): the box of "keys"
  held, the cursor inside it, `key e`: one box is left, up to the cursor, and the
  notes after it are in no box, in the window and in the file. A box of samples
  is cut well, and Split at the Grid cuts one of notes well. A design error: the
  host's report of a cut names what a box holds by its server buffer, and a
  sequence has none (`crates/clausters-editing/src/multitrack.rs:1568`), so the
  new box has no source and `lane_lists`
  (`crates/clausters-document/src/multitrack/picture.rs:1439`) drops it without a
  word. Split at the Grid cuts in the document, which is where this one belongs.
  Missing test: a box over a sequence cut at the cursor gives two regions, the
  second with its window where the first ends.
  **Fixed 2026-12-24:** the cut is read by the region its new box is a half of
  (`half_of`, `crates/clausters-document/src/multitrack/picture.rs`), so a half
  whose source has no buffer is that region's source, in `lane_lists` as in
  `cut_half`. A box around a loop goes the same way and its halves keep the
  loop. Test: `a_cut_of_a_box_in_no_buffer_keeps_both_halves`.

- ✅ **Join makes an empty box of two boxes of notes** *(2026-12-24, exploring
  fades and tuplets together)*. **Loses work**; one undo brings it back. Steps
  (scene `multitrack`): "keys" held, `key d ctrl`, the first box added with
  `Ctrl` and a click, `key j`: one long box with no notes, which no double click
  opens. Two boxes that touch and do not read on from each other are joined into
  a source of segments, which is for samples, and the guard that says so ("one of
  these boxes is not a window onto samples") only asks that there is a window
  (`read_join`, `picture.rs:1112`). A programming error, and until boxes of notes
  are joined into one sequence, which is a feature to decide, it is refused with
  that reason. Pieces that do read on are joined well. Missing test: beside
  `a_join_that_cannot_be_stated_says_which_of_the_cases_it_is`, two boxes over a
  sequence that do not read on.
  **Fixed 2026-12-24:** what a join knows of its sources is one value
  (`Takes`, `picture.rs`), which says which of them are sequences, and boxes
  over one that do not read on are refused with "boxes of notes join only where
  each reads on from the one before". Joining them into one sequence stays a
  feature to decide. Test: `boxes_of_notes_that_do_not_read_on_are_not_joined`
  (`crates/clausters-editing/src/multitrack.rs`).

- ✅ **A sequence that ends inside a triplet's beat converts to a copy that
  cannot be saved** *(2026-12-24, exploring the tuplets of a conversion)*.
  **Loses work.** Steps (scene `notes`): the grid at 1/8 T, two notes drawn at
  2:2.0 and 2:2.33, File > Convert to Notation..., OK with the form as it
  opens, `Ctrl+Shift+S` in the copy: no file, and "a group of 3 in the time of
  2 lasts 1/6, which is not a written value". One, two, four or five triplet
  eighths fail and three or six save. A played phrase whose last note is alone
  on its beat fails too, where the values chosen read that note as a triplet
  (scene `notes_played`, `Eighth` and `Triplets`). A programming error: after
  the last note only the rests the section already states are written, so the
  tuplet of the last beat is not filled
  (`crates/clausters-document/src/events/transcription.rs:808` for voices and
  `:1181` for one voice with ties), and the emitter refuses it (`filled`,
  `crates/clausters-notation/src/mei.rs:1123`). Missing tests: one to six
  triplet eighths, in both writings, make a page that `sheet_to_mei` accepts;
  a converted copy is saved.
  **Fixed 2026-12-24:** the rests that end the tuplet of the last note are
  written where the section states none (`Grids::rest_of_tuplet`), for voices
  and for one voice with ties. Test:
  `a_sequence_that_ends_inside_a_tuplet_makes_a_page`, one to seven triplet
  eighths in both writings.

- ✅ **A converted copy closes without asking** *(2026-12-24, exploring the
  tuplets of a conversion)*. Loses what the form was answered, and with the
  first entry above it loses it after a refused save. Steps: convert, then
  File > Close in the copy: it closes, and its title never had a star. A design
  error: a roll takes what it opened with as what its file holds
  (`NotesEditor::new`, `notes/editor.rs:454`), and a copy has no file. Missing
  test: a roll opened over a conversion's copy is `unsaved()` with no path and
  asks before it closes.
  **Fixed 2026-12-24:** a roll is opened saying whether what it holds is in no
  file (`unsaved`), and a converted copy says so: its title has the star and
  closing it asks. Test:
  `a_roll_asks_how_before_it_converts_a_take_into_a_page_of_its_own`.

- ✅ **A render leaves the notes out** *(2026-12-24, giving a track an
  instrument)*. A box of notes is silent in every render of the multitrack: a
  mixdown, the stems, a render in place, a freeze. `render`
  (`crates/clausters-editing/src/render.rs`) sounds the mix and its takes and
  is given no notes, while a play is given them apart
  (`MultitrackPlayback::notes`, from `MultitrackEditor::placed_notes`). The
  manual says a render plays what the multitrack plays, sample for sample.
  What it takes: the job carries the placed notes, the offline score carries
  their lane, the defs of the instruments go before it as the effects' do,
  and a frozen track goes on naming no instrument. Missing test:
  `crates/clausters-app-engine/tests/render.rs`, a box of notes heard in a
  render as in a play. *Found 2026-12-24, exploring a track's instrument:* Glue
  over boxes of notes is the worst of them, since it puts a silent box of
  samples where the notes were and says only "Glue"; a freeze keeps the notes,
  and only its sound is lost. Until a render has them, a refusal with its reason
  avoids the loss.
  **Fixed 2026-12-24:** a render's score carries a lane of the notes its boxes
  play, as a play is given one, and the defs of their instruments; one the
  engine keeps no def of is refused with its name. The offline render had no
  lanes, and now takes `/lane_new`, `/lane_set` and `/lane_free` and feeds them
  block by block (`crates/clausters-server/src/server/render.rs`). A frozen
  track places no notes, in a render or in a play, where it used to sound them
  over its own render; and an edit of a sequence takes a measured sum it sounds
  in off its row. Tests: `a_box_of_notes_is_rendered_as_it_plays`,
  `a_score_s_lane_sounds_where_its_transport_stands` and
  `a_group_shows_either_view_and_its_sum_measured`.

- ✅ **A master of another width after a play silences the tracks of samples**
  *(2026-12-24, exploring the master's loudness)*. **A wrong result, and it
  stops the work**: only saving and opening the file brings the sound back.
  Steps (scene `multitrack`): `key m alt`, `key space`, `wait 2`, `key space`,
  the master's width to Mono or 5.1, `key space`: the clock runs and every track
  of samples is dead, while the notes sound. The undo leaves it dead, and so
  does the change made while it plays; made before the first play, it works. A
  programming error: a new width makes the graph again
  (`crates/clausters-editing/src/instance.rs:926`) and its readers name the same
  fed buffers, whose rings are handed over once
  (`crates/clausters-server/src/dsp/fed.rs`), while the application keeps its
  takes as given (`tracks.taken`,
  `src/editing/multitrack_runs.rs:1374`) and feeds no new buffer. Missing test:
  in `crates/clausters-app-engine/tests`, a track of samples played, the width
  changed and played again is heard, stopped, rolling and after an undo;
  `a_master_of_another_width_makes_the_multitrack_again` reads only the
  messages.
  **Fixed 2026-12-24:** a fed stream has one reader at a time and not one in
  its life: a reader freed, or gone to another buffer, gives the rings back
  with how far it read (`Fed::give`, `crates/clausters-server/src/dsp/fed.rs`),
  and the node made again over the same buffer takes them. The applications
  keep their takes as given and had nothing to change. Test:
  `a_multitrack_member_plays_and_follows_an_edit_in_its_application`, the
  width changed stopped and rolling.

- ✅ **A box of notes moved to a track of another width sounds through the track
  it left** *(2026-12-24, a random walk of edits)*. **A wrong result, heard.**
  Steps (scene `multitrack`): `key r`, `drag 950 520 950 450`, which takes the
  notes from "keys" to "bass", and a play from 4:1: the meter of "keys", now
  empty, moves, and "bass" has none, so its fader, mute, effects and instrument
  are not the notes' until the file is opened again. The host's log has it:
  "instance ...'s 'voices' slot is not built of the same members as ...". Seen
  in three sessions, to "bass" and to "tone"; a box of samples moved between the
  same tracks is right. A programming error: a clip that changes track is moved
  as the slot it is (`Op::Move`, `crates/clausters-editing/src/instance.rs:2084`),
  the server refuses a slot whose members differ
  (`crates/clausters-server/src/osc/translate/graph.rs:870`), as the voices' do
  between a mono track and a stereo one, and the instance takes the move as done.
  Such a clip has to be made again, as one of another width is. The slots of
  samples are built by the track's width too (`track_graph`,
  `crates/clausters-core/src/graphs/mixer.rs`), so a move of samples between two
  tracks that keep different widths is to be tried with it. Missing test: in
  `crates/clausters-app-engine/tests/multitrack_playback.rs`, a box of notes
  moved from a stereo track to a mono one is heard through the second and not
  the first; `a_box_of_notes_keeps_its_bus_across_a_move_and_gives_it_back` reads
  only the messages, between tracks of one width.
  **Fixed 2026-12-24:** a clip remembers how wide the track it was made in is
  (`ClipState::width`), and on a track of another width it is freed and made
  again with its bus, samples and notes alike. The rule of the server
  stays: a slot moves between instances only where both build it of the same
  members. Tests: `a_box_of_notes_moved_to_a_track_of_another_width_is_heard_there`
  and the move of `a_box_of_notes_keeps_its_bus_across_a_move_and_gives_it_back`.

- ✅ **An effect's control taken back to its default goes on sounding as it was**
  *(2026-12-24, exploring the mixer's strip whole)*. **A wrong result, heard**:
  the mix heard is not the one shown nor the one saved. Steps (scene
  `multitrack_sounds`): Start 4:1 and End 4:3, "drive" inserted in the master,
  played (I at -16.5), its amount dragged from 2 to 10.7 (-8.1), `Ctrl+Z` and
  played: the panel says 2 and I is still -8.1. A snapshot recalled does the
  same, on a track's effect too. Between two values set by hand the undo is
  right. A programming error over a gap of the design: an effect holds only the
  values set by hand and only those are planned (`ports_of`,
  `crates/clausters-document/src/multitrack/nodes.rs:306`), and what is sent
  walks the ports planned now (`moved`,
  `crates/clausters-editing/src/instance.rs:795`), so one that left the plan is
  told nothing; and the plan knows a control's name and not its default
  (`EffectDef`, `nodes.rs:330`), which the catalog has. From the source, a
  plugin's instrument, settings pasted from an effect never touched and a curve
  removed from such a control do the same. Missing tests: in `instance.rs`, a
  value that leaves an effect gives a set of the default; in
  `crates/clausters-app-engine/tests/multitrack_playback.rs`, a control set,
  undone and played sounds as before.
  **Fixed 2026-12-24:** the plan carries what each def leaves its controls at
  (`EffectDef::defaults`, `PlannedEffect::defaults`), and an instance keeps what
  a node is worth and not only what it was told, so a value that leaves the
  effect, and a control whose curve goes, are set to the def's value. An
  effect inserted is still told only what was set by hand. A track's
  instrument that is a plugin goes the same way. Test:
  `a_control_nothing_sets_any_more_is_told_its_def_s_value`.

- ✅ **A curve over an effect's control goes from 0 to 1** *(2026-12-24,
  exploring a track's instrument)*. **A wrong result.** Steps (scene
  `multitrack_sounds`): "tone filter" inserted in "keys" (1200 Hz, from 100 to
  10000), the secondary button on the track's header, Add tone filter freq
  Curve: the row reads "freq 1.00" with the line at its top, and the first point
  drawn puts the control at its minimum. No value of its range can be drawn. A
  design error: the curve starts at 1200 in the document, but its target is
  written with no range (`CurveTarget::write`,
  `crates/clausters-document/src/multitrack/target.rs:64`, through
  `blank_curve`, `:194`), `range`
  (`crates/clausters-editing/src/points.rs:154`) takes 0 to 1 for it, and the
  first point writes every other one held to that. Only the catalog knows a
  control's range, and its `warp`, and nothing brings them to the curve. From the
  same place, the row is called "freq" with no word of its effect, so two
  effects with a `freq` read alike. Missing test: in
  `multitrack_operations/tests.rs`, a curve asked for over a control of 100 to
  10000 is drawn over that range, and its first point leaves the others at the
  control's value; `an_effect_s_control_gets_a_curve_at_its_value` reads only
  the document.
  **Fixed 2026-12-24:** whoever asks for a curve over an effect's control hands
  it what the catalog says of the control (`ControlFacts`,
  `crates/clausters-document/src/multitrack/target.rs`), and the curve keeps
  its range in its target, which every lane already read, and its effect's name
  with the control's. A send's curve is drawn over its port's range too. A curve
  made before this keeps 0 to 1 until it is made again. What the `warp` says is
  an entry of its own, "A curve over an exponential control is drawn on a
  straight scale". Test:
  `a_curve_over_an_effects_control_is_drawn_over_its_range`.

- ✅ **An automatic crossfade stays when its overlap is gone, in Layer and in
  Replace** *(2026-12-24, exploring the fades)*. **A wrong result**, heard and
  saved. Steps (scene `multitrack`): `drag 830 440 774 440` ("loud" a beat over
  "comp"), Edit > Overlap > Replace What Is Behind, `Alt+Left`: "comp" is cut
  where "loud" starts, nothing overlaps, and "loud" still comes in over a whole
  second. With Layer, "loud" moved clear of "comp" leaves both with their long
  fades. A programming error: `settle`
  (`crates/clausters-document/src/multitrack/area.rs:798`) calls
  `picture::crossfaded` only where the policy is `Crossfade`, and that function
  is also what takes a crossfade away. Missing test: a move settled with
  `Replace` and with `Layer`, and no region without an overlap keeps a fade
  that is a crossfade's.

  The same is left by verbs that never settle the track, in every mode:
  - a box cut out of a crossing with `Ctrl+X` leaves the other with a fade as
    long as the crossing was, which Delete does not (`copy::cut`,
    `crates/clausters-document/src/multitrack/copy.rs:178`, sent by
    `src/multitrack/editor/selection.rs:112`);
  - a box of a crossing stretched has a fade longer than the overlap (1.25 and
    1), since the fades are scaled and nothing more (`stretch` and `stretch_to`,
    `crates/clausters-document/src/multitrack/regions.rs:785`);
  - Trim the Start to the Cursor leaves both fades on boxes that no longer touch
    (`trim_to`, `regions.rs:518`), and a box muted leaves the other fading,
    where the code says that a muted box crosses nobody (`regions.rs:412`):
    whether a mute writes fades is to be settled. Deleting an area is to be read
    with them.

  A design error: each verb chooses whether it settles the track, against "An
  edit of boxes changes the tracks it reaches" in `docs/app-behavior.md`, where
  a crossfade is as long as its overlap. The rule belongs where every edit of a
  lane passes. Missing tests: after a cut, a stretch and a trim of a box of a
  crossing, both crossfades are the overlap's or are gone.
  **Fixed 2026-12-24:** `area::stated`, which every verb answers through,
  states a lane whose regions changed place with its crossfades as long as their
  overlaps (`TakeLane::follow_overlaps`), and `area::settle` asks
  `picture::crossfaded` under every policy, told only whether new ones are made.
  Cut answers through `stated`, and a trim and a stretch take the window's
  policies as a move does. A reverse, which swapped the fades, leaves a
  crossfade on the edge that crosses. The test
  `the_crossfade_switch_acts_on_the_edits_that_follow` asserted the fault and
  was changed. What a mute does is an entry of its own, "A muted box and its
  crossfade: the question". Tests:
  `no_verb_leaves_a_crossfade_its_overlap_does_not_have`,
  `a_crossfade_is_left_alone_where_no_edge_moves`.

- ✅ **Automatic fades turned off and on take the preference's length**
  *(2026-12-24, exploring the fades)*. **A wrong result.** Steps (scene
  `multitrack`): Preferences > Editing > Automatic fades at 200 ms, then Edit >
  Automatic Fades twice: every box that states no fade goes from 15 ms to 200,
  in a multitrack with work in it, which `docs/app-behavior.md` says keeps its
  own. A design error: off is the absence of the document's fade
  (`Defaults::fade`, `crates/clausters-document/src/multitrack.rs:1660`), so
  there is nowhere to keep the length and the shape while it is off, and
  turning it on asks the preference (`fade_to_turn_on`,
  `src/multitrack/editor/document.rs:383`). What it takes: whether the fades
  are on, apart from what they are, in the document and in its file. Missing
  test: `the_automatic_fades_are_the_multitrack_s_default`, with work in the
  multitrack and a preference of another length.
  **Fixed 2026-12-24:** the fade that stood when the automatic fades were turned
  off is kept in the document beside the one that sounds
  (`Defaults::fade_kept`) and saved with it, and turning them on gives it back
  (`Defaults::turn_fades`). The preference is asked only by a multitrack that
  never had one. Test: `the_automatic_fades_are_the_multitrack_s_default`.

- ✅ **A snapshot does not keep an instrument's controls** *(2026-12-24,
  exploring the mixer's strip whole)*. **A wrong result.** Steps (scene
  `multitrack_sounds`): "keys" with "bell", Track > Snapshots > Take a Snapshot,
  its decay and a fader moved, Recall the Last Snapshot: the fader comes back and
  the decay does not. A programming error, since `91865bc93`: `strip_of` and
  `recall` (`crates/clausters-document/src/multitrack/snapshots.rs:159` and
  `:225`) read the track's effects and not its instrument. Missing test: a recall
  puts back an instrument's value. **The question** beside it: a send's tap is
  not kept either, which the module says (levels, pans and mutes) and the manual
  does not ("sends"): whether a tap, an output and a meter's point are values of
  the mix, or the manual says which are kept.
  **Fixed 2026-12-24:** a strip's effects in a snapshot end with its instrument,
  under the id an instrument has, and a recall writes its values back as an
  effect's. Each names its def, so another instrument put in its place keeps its
  own values. The question of a send's tap is an entry of its own, "What a
  snapshot keeps of a send: the question", and the manual says what is kept.
  Test: `a_recall_puts_an_instrument_s_values_back`.

- ✅ **The last track of a group cannot be dragged out, and takes in the one
  below** *(2026-12-24, exploring the mixer's strip whole)*. **A wrong result**:
  a track is routed anew. Steps (scene `multitrack_sounds`): "bass" and "keys"
  held, Track > New Group, a track added under it, the header of "keys" dragged
  to the empty space under the last: "keys" stays, and the other track goes into
  the group with its output. With the group at the end nothing happens. The
  manual says that it comes out. A design error: the host knows the row in the
  hand and where it was let go of, and its report has only the new order, from
  which `contain_by_place`
  (`crates/clausters-document/src/multitrack/routing.rs:468`) guesses the row
  that moved; two neighbours swapped read either way, and an order that did not
  change says nothing. Missing tests: beside
  `a_row_moved_takes_the_folder_it_lands_in`, which never drags the last, the
  last of a group dropped under the track below; and, at the gesture, the same
  with the group at the end.
  **Fixed 2026-12-24:** the window reports the track let go, the row it is right
  above and whether it was let go under the stack (`"track_moved"`), and the
  document places it (`routing::drop_row`). The guess over two orders is gone:
  `contain_by_place` is left with the rows a report adds, by the same rule.
  Tests: `a_row_moved_takes_the_folder_it_lands_in`, with the last of a group
  under the row below it and under the stack, and the gesture in the host's
  test of a track's header.

- ✅ **The first note of a tuplet sounds shorter than the others where it was
  played early** *(2026-12-24, exploring the tuplets of a conversion)*. A wrong
  result, a small one. Steps (scene `notes_played`): convert with `Sixteenth`
  and `Triplets`, View > Events: the note at 1:3.00 is written 1/12 and sounds
  0.25, its fellows 0.333. Any other note drawn in the copy corrects it, and
  the undo brings the short one back. A programming error: `marks_of`
  (`transcription.rs:1253`) takes the step from the beat the note was played
  in and not from the one it is written in, so a note a hair early is measured
  on the grid of the beat before. Missing test: a triplet whose first note is
  0.01 early has three notes that sound alike.
  **Fixed 2026-12-24:** the step a sounding length is measured by is that of the
  beat the note is written in. Test:
  `the_first_note_of_a_triplet_played_early_sounds_as_the_others`.

- ✅ **A note drawn and undone leaves the roll's file changed** *(2026-12-24,
  exploring the tuplets of a conversion)*. Misleads. Steps: any roll with a
  file, a note drawn, `Ctrl+Z`: the star stays with nothing left to undo, and a
  close asks to save. Moving a note and undoing it clears it. A programming
  error: `NotesEditor::unsaved`
  (`crates/clausters-apps/src/notes/editor.rs:541`) compares the sequences
  whole, and their equality takes in `next_id`
  (`crates/clausters-document/src/events.rs:158`), which never goes back.
  Missing test: a note drawn and undone, and the editor is not `unsaved()`.

  The multitrack has the same fault by another route: a Freeze or a Glue undone
  leaves its star. `unsaved_contents` (`src/multitrack/editor/document.rs:284`)
  compares the whole file, and the file is written with every take the window
  holds, the render the undo let go of among them (`snapshot`, `:136`). One rule
  for both: what an undo does not take back is not a change. Missing test: a
  freeze landed and undone is not `unsaved_contents()`.
  **Fixed 2026-12-24:** the roll compares its sequence without the ids it has
  minted (`EventSequence::says_as`), and the multitrack leaves out the sources
  its file has not, unless a hand put them in the list alone (`listed`), since
  with the tracks as saved nothing reads them. Tests:
  `a_note_drawn_and_undone_is_nothing_to_save`,
  `a_freeze_undone_leaves_nothing_to_save`.

- ✅ **Open... on a page over a sequence closes its dialog and says nothing**
  *(2026-12-24, exploring the tuplets of a conversion)*. Misleads. Steps (scene
  `notes`, the page's window): `Ctrl+O`, the path of a `.mei`, Enter: the page
  stays as it was, with no word, where New is refused with "a page over a
  sequence has no file of its own". A programming error: over a sequence the
  page refuses only `close_file` before it is asked
  (`crates/clausters-apps/src/score/editor.rs:469`), so New, Open... and Open
  Recent read as enabled, and the reason `file::change_file` gives for an open
  is lost on its way to the status line (where, not traced). Missing test: over
  a sequence, the score editor's `new_file`, `open_file` and recent files read
  refused, as the roll's test
  `a_client_s_roll_has_new_open_and_close_file_and_a_view_none` has it.
  **Fixed 2026-12-24:** a page over a sequence has no New, Open..., Open Recent
  or Close File in its menu, as a roll over another window's sequence has none,
  and the keys of the three read refused with the reason, so no dialog asks for
  a path that will not be opened. Test: in
  `an_edit_on_the_page_of_a_sequence_is_an_edit_of_the_sequence`.

- ✅ **The crossfade's panel keeps the window it had after an undo or a redo**
  *(2026-12-24, exploring the fades)*. Misleads. Steps (scene `multitrack`):
  "loud" a beat over "comp", "comp" held, View > Crossfade, the cursor at
  3:2.5, `key e`, `key z ctrl`: the panel stays on the shorter crossing, with
  the corner of a fade out of sight; and a crossing a redo brings back while
  the panel says there is none is drawn an eighth of the width. Closing the
  panel and opening it again corrects it, and undoing a drag does not show it. A
  programming error, read from the source and not traced: `crossing_picture`
  changes `crossing_framed` while it reads
  (`src/multitrack/editor/crossfade_panel.rs:173`), so the window is stated
  once; a step that reaches the whole picture drops that answer and asks for
  another (`src/editing/reached.rs:166`), which no longer states it. Missing
  test: in `multitrack_operations/tests/reaches.rs`, a split inside the
  crossing and its undo, and what the window is told last holds the wide
  crossing's `view_start` and `view_len`.
  **Fixed 2026-12-24:** the panel knows whether the view its last picture put
  was told (`Put`), and a picture dropped for a whole one asked for after it
  says so (`untold`), so the next states the view again. Test:
  `a_step_back_to_a_crossing_puts_the_panel_s_view_on_it`.

- ✅ **A strip's buttons open the effects' panel as it was left**
  *(2026-12-24, exploring a track's instrument)*. Misleads, a little. The panel
  of the effects scrolled down and closed, and then the button: the browser is
  above what is seen, where the manual says that it opens "with the instruments
  to choose from". A programming error, since `91865bc93`: the button chooses the
  kind and the row and not the scroll (`src/multitrack/editor/mixer_panel.rs`).
  Missing test: after the button the browser is in view.

  The effects' button beside it has the other half: once an instrument was
  chosen anywhere, "No effects" of a group or of the master opens the browser at
  Instruments, with the last one chosen and Insert enabled, over a chain that
  plays no notes. It sets neither the kind nor the scroll (`show_chain`,
  `mixer_panel.rs:1227`). Missing test: after a track's instrument button, the
  effects' button leaves the kind at Effects.
  **Fixed 2026-12-24:** both buttons go by one rule: the panel is shown from its
  top, with its browser at the effects or at the instruments (`show_chain`,
  `Effects::browse`). Test: `a_track_s_instrument_is_chosen_in_its_strip_and_by_a_script`, in
  `src/editing/multitrack_operations/tests.rs`.

- ✅ **A bypass undone leaves its mark in the chain's row** *(2026-12-24,
  exploring the mixer's strip whole)*. Misleads. Steps (scene
  `multitrack_sounds`): "drive" in the master, Bypass, `Ctrl+Z`: the row keeps
  the "-" with the box clear. A programming error: what says that the panel is
  composed again (`effects_layout`,
  `src/multitrack/editor/effects_panel.rs:251`) leaves the bypass out, and what
  the hand's own path asks (`reshapes`, `src/effects.rs:730`) has it: two lists
  of what makes a row. Missing test: an undo of a bypass corrects the row.
  **Fixed 2026-12-24:** what makes a row of the chain is one list (`row_of`),
  read by what the hand asks and by what says that the panel is composed again.
  Test: the effects' panel's, where a bypass is undone, in
  `src/editing/multitrack_operations/tests.rs`.

- ✅ **The effects' panel does not say what it moves, and cuts its values**
  *(2026-12-24, exploring the mixer's strip whole)*. Cosmetic. A control dragged
  leaves the status line as it was, since the control has neither a label nor a
  tip (`Effects::sections`, `src/effects.rs:376`), where a strip's has one; and
  "2792 Hz" is cut to "2792 ...", since the name and the value share what the
  slider leaves whatever they hold. Programming errors. Missing tests: every
  control of the panel has its name as its tip; the value's label is as wide as
  the longest text of its control's range.
  **Fixed 2026-12-24:** each control has its name as its tip, which is also what
  the status line calls it, and the value's text has the width of the longest
  its control's range writes (`text_width`). Test:
  `a_value_has_room_for_the_longest_of_its_range`.

- ✅ **The edge of a cut inside a fade is not the automatic fade** *(2026-12-24,
  exploring the fades)*. Misleads, a little. Steps (scene `multitrack`): the
  fade in of "saw" dragged to a beat and a half, the cursor at 2:2, `key e`:
  with both pieces held the inspector's Fade out reads `+0:0.000`, and each
  alone reads 0:0.015. A design error: the piece that keeps the fade has it as
  long as itself (`cut_fades`,
  `crates/clausters-document/src/multitrack/edit.rs:1148`), so with the edge's
  own fade the two are longer than the piece and `Region::edges` shortens both
  in proportion: 14.8 ms and 15. Missing test: the effective edges of each
  half, in `a_cut_inside_a_fade_shortens_it_and_the_cut_fades_by_default`. The
  field compares finer than it shows (`fields::reading`, `src/fields.rs:56`),
  which is right by its own rule and reads as a fault: worth a test of values
  equal at the figures shown.
  **Fixed 2026-12-24:** the fade kept is as long as its half beside the edge of
  the cut (`cut_fades`), so both are heard as long as they state. Tests:
  `a_cut_inside_a_fade_shortens_it_and_the_cut_fades_by_default`, which reads
  the effective edges now, and
  `a_cut_inside_a_crossfade_leaves_the_other_box_as_it_was`.

- ✅ **A bus has no life of its own: no name that lasts, no owner, no delete**
  *(2026-12-24, exploring a track's output)*. Misleads. Three faces of it, in
  the scene `multitrack` with a group made and Track > Add a Bus twice. The
  group converted to a folder, "Bus 2" and "Bus 3" become "Bus 1" and "Bus 2"
  in the grid and in the strips, since an unnamed bus is called by its place
  (`bus_label`, `src/multitrack/editor/mixer_panel.rs:327`) while a track is
  given a name when it is made; the signal goes where it went. A group deleted
  by its header leaves its bus, a "Group 1" column that is still offered as a
  send and leads nowhere: the rule that drops it is in `sum_folder` alone
  (`mixer_panel.rs:1606`), and a track deleted goes through the rows
  (`crates/clausters-editing/src/multitrack.rs:1756`), which look at no bus. And
  the track of a return deleted leaves the sends to its bus, with nothing
  playing it, and no verb of the window or of a client takes a bus away. The
  group's bus is a programming error; the names and the missing verb are a
  design error. **The question:** when a return is deleted, whether its bus and
  the sends to it go with it, or the bus stays and has a delete of its own.
  Missing tests: a group converted leaves the other buses' names; a group
  deleted leaves no bus unless something else uses it, and one undo brings both
  back.
  **Fixed 2026-12-24** but for the question, which is an entry of its own now
  ("A return deleted leaves its bus and the sends to it"). A bus is given a name
  when it is made (`picture::fresh_bus_name`), as a track is, so another that
  goes does not rename it; and a group deleted takes its bus with it unless
  something else uses it, by the rule of one that stops summing
  (`routing::sum_off`), in one step of the history. Tests:
  `a_group_deleted_leaves_no_bus_that_nothing_uses`,
  `a_bus_made_has_a_name_of_its_own` and
  `a_bus_added_keeps_its_name_when_another_goes`.

- ✅ **Nothing shows that a track is frozen** *(2026-12-24, exploring a track's
  instrument)*. Misleads. Steps: Freeze in the menu of "keys": its header is the
  same, an effect can be put in it, and nothing says that it is not heard; only
  the menu does, with Unfreeze. A design error: the host is told which tracks
  are frozen and reads it for the menu alone
  (`crates/clausters-gui/src/host/elements/multitrack/context.rs:390`). To
  settle: the mark on the row and on the strip, and what the chain of a frozen
  track says or refuses. Missing test: the row of a frozen track is drawn with
  its mark.
  **Fixed 2026-12-24:** the header of a frozen track has a snowflake before its
  name (`Multitrack::header_label`), the button of its strip's effects says
  "Frozen:" before them, and its chain in the effects panel says that it plays
  its render and that what is changed there is heard once it is unfrozen.
  Nothing is refused: the chain is the document's, and Freeze says that it stays
  as it was. Tests: `a_frozen_track_is_marked_in_its_header`,
  `a_frozen_track_unfreezes_at_once`.

- ✅ **The manual does not say that Play starts at the time range**
  *(2026-12-24, exploring the mixer's strip whole)*. With a range selected, Play
  goes from its start and stops at its end, wherever the position cursor is: the
  rule is in the code (`space`, `crates/clausters-editing/src/pass.rs:122`), and
  `crates/clausters-editor/docs/applications.md` says "from the position cursor".
  It is written in "The transport" and in `docs/app-behavior.md`.
  **Fixed 2026-12-24:** the table of "The transport" says that what is selected
  plays, from its start to its end, and `docs/app-behavior.md` has the rule
  (`pass::space`).

- ✅ **What the manual says of a conversion is not what comes back**
  *(2026-12-24, exploring the tuplets of a conversion)*. Two sentences of
  `crates/clausters-editor/docs/notes.md`. "Notes all at one velocity ... come
  back at an `mf`": the first of each bar comes back at 88, by the stress of
  the downbeat ("The defaults stress the downbeat and nothing else",
  `docs/decisions/notation.md`), and the test
  (`a_velocity_converted_is_its_dynamic_there_and_back`) allows 8 either way.
  "What it sounds follows from what is written": a copy keeps the lengths that
  were played (0.75 of a beat for a quarter, scene `notes`) with nothing on the
  page that says so, and its file, opened again, sounds them whole ("A sounding
  length is not written onto the page"). The first is the manual's to correct.
  **The question** for the second: whether the copy says that its lengths are
  not the page's, or the save does, or the conversion leaves them out.
  **Fixed 2026-12-24** but for the question, which is an entry of its own now
  ("A page converted from a roll sounds lengths it does not show"): the manual
  says that the first note of each bar comes back a little louder, and why.

- ✅ **A bent fade is ticked in no entry of the secondary button's lists**
  *(2026-12-24, exploring the fades)*. The manual says, after naming the menus,
  that "the lists of shapes then say Bent", and only the inspector's and the
  panel's do (`src/multitrack/editor/picture.rs:37`). To settle: a ticked entry
  that cannot be chosen, or the sentence. With it, the panel's sentence for no
  crossing, "Hold a box that crosses another", where two boxes were cut at one
  place and end together: it is right by the rule (such boxes cross nowhere),
  and the box held is seen over another.
  **Fixed 2026-12-24:** the manual says which lists say Bent, the inspector's
  and the panel's, and that the menus tick none, since they list only what can
  be chosen; and the panel with no crossing asks for one of two boxes where the
  first ends over the start of the second, which is what a crossing is.

- ✅ **Showing a track's curves is an edit** *(2026-12-24, exploring the mixer's
  strip whole)*. Misleads. Steps: the `A` of a track with curves: the title gets
  its star, the undo walks through it, and the status line says "Automation off",
  which is also the name of the mode in which no curve plays. Against "What
  changes only the view is not" in the manual and the same rule in
  `docs/app-behavior.md`. A design error: `Automation::visible` is in the
  document and is written with the tracks
  (`crates/clausters-document/src/multitrack/picture.rs:660`), where the take
  lanes shown are the view's (`TrackView`, `src/multitrack/view.rs`). To settle:
  what the first `A` of a track with no curve records, since it makes one.
  Missing test: the `A` of a track with curves adds nothing to the history.
  **Fixed 2026-12-24**, and not as the entry has it: that which curves are shown
  is the document's is a decision ("A track hidden is the document's, and is out
  of sight in every view", `docs/decisions/apps.md`), since it is part of
  opening a multitrack again as it was left. What misled is what is fixed: the
  manual and `docs/app-behavior.md` say that it is an edit, the header's `A`
  reads "Curves shown" or "Curves hidden" and no longer the name of a mode, and
  its step in the history is "show a track's curves" or "hide a track's curves".
  Tests: `a_list_stated_whole_is_named_by_what_was_done_to_it`,
  `each_control_of_a_header_has_its_reading`.

- ✅ **A recording does not count what the plugins add** *(left by "Recording
  into the multitrack", 2026-12-24)*. A region recorded reads its file later
  by the device's round trip. While an effect with a latency plays (a
  lookahead limiter, a linear phase equalizer), the server delays every other
  path to it, so all that is heard is later by that much too, and a take
  played along with it lands late.
  **Fixed 2026-12-24**, and the premise was wrong: the server delayed nothing in
  a multitrack. An insert that reads and replaces its bus was taken for a
  feedback path, and the groups an application orders itself were not admitted,
  so a track through such an effect was heard late beside the others. Now a bus
  is a sum per overwrite, the applications say that their order is the signal's
  (`/group_sortMode` 2, `Group.compensate`), and a plan is held to the nodes it
  is about, so a note does not suspend it. What is heard late is read by the end
  mark, the recording and the renders. With it, a def's latency is its longest
  path and no longer the sum of its channels', and `XOut` is read as the reader
  it is. Tests: `a_recording_counts_what_the_effects_add`,
  `an_effect_that_is_late_delays_what_plays_beside_it`,
  `a_render_starts_where_its_outputs_do` and those of
  `crates/clausters-server/tests/compensation.rs`.

- ✅ **Working on one channel of a take** *(decided with the user,
  2026-10-28, settling how a paste fits a take of another width)*. An audio
  editor chooses the channel of a file it works on, for a stereo take as for
  a wider one: a selection names its channels as well as its span, and a
  copy, a paste and an edit act on those. The paste's rules (Found by use,
  "A file of fewer channels is drawn silent where it is played") read the
  chosen channel as where a block lands. A paste over a span of chosen
  channels that keeps the others' contents needs a take whose channels can
  hold different parts, which the parts list does not yet: that is the
  design question this entry carries.
  **Done 2026-12-24.** The channels an edit acts on are a state of the file's
  view, chosen by a click on a channel's ruler, by the Edit menu or by
  `edit_channels` (`editChannels`); the ones left out are dimmed. The design
  question is answered without a parts list per channel: what an edit made of
  the chosen channels goes over them by a render of the span
  (`docs/decisions/apps.md`, "An edit of some channels is a render of the
  span, not a list per channel"). Tests:
  `an_edit_of_a_chosen_channel_goes_over_it_alone`,
  `a_paste_over_a_channel_leaves_time_where_it_was`,
  `an_edit_of_a_channel_leaves_the_others_as_they_were` and
  `effects_over_chosen_channels_leave_the_others_as_they_are`.

- ✅ **A track's comment is lost as soon as its field is left** *(2026-12-24,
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
  **Fixed 2026-12-25:** a text field's report is read in one place for every
  panel (`turn::typed`), its text being the event's tag, and a field's focus
  told from the word "focus" by the number that comes with it
  (`turn::of_focus`). The test sends the text as a field does.
- ✅ **The effects' browser turns a name typed into "null" and stays empty**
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
  **Fixed 2026-12-25:** the search and the preset's name are read by the same
  `turn::typed` as the comment. Test:
  `the_browser_lists_what_the_name_typed_holds`.
- ✅ **A preset's name stays for another effect, and one press writes over the
  preset** *(2026-12-24, exploring the mix)*. **Loses work**: a preset is a file
  and no undo brings it back. Steps (scene `multitrack_studio`): a compressor's
  settings saved by a name, another track's chain chosen, a compressor inserted
  there: the name is still in the field and "Replace preset" lit, with nothing
  typed. A design error: `preset_name` is the panel's, and neither `chain_chosen`
  (`src/multitrack/editor/effects_panel.rs`) nor a choice in the chain clears it.
  Missing test: after another effect or chain is chosen the name is empty and the
  button disabled.
  **Fixed 2026-12-25:** choosing an effect, or another chain, goes through one
  function (`Effects::choose`), which clears the name. Test:
  `the_effect_chosen_and_its_preset_s_name_go_together`.
- ✅ **An undone move in a chain leaves the other effect chosen** *(2026-12-24,
  exploring the mix)*. Misleads: the next Remove or slider acts on the wrong
  effect. Steps: two effects on a track, the first chosen, Down, `key z ctrl`. A
  design error: `Effects::selected` (`src/effects.rs`) is a place in the chain,
  where the document names an effect by its id. Missing test, beside
  `an_undone_insert_takes_its_row_from_the_effects_panel`: the effect chosen after
  the undo has the id it had.
  **Fixed 2026-12-25:** the effect chosen is kept by its id and its place is
  asked of the chain when it is needed (`Effects::place`). Test:
  `the_effect_chosen_and_its_preset_s_name_go_together`.
- ✅ **A roll keeps the history of the tune it let go of, and an undo writes it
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
  this test.
  **Fixed 2026-12-25:** `object_id` answers for the notes editor too, so the
  order closed is the one its window writes in. Test:
  `a_roll_that_lets_its_tune_go_has_nothing_of_it_to_undo`. The design error
  beside it is an entry of its own, "A roll that lets its tune go empties the
  page beside it: the question".
- ✅ **The `L` of a track's header answers nothing** *(2026-12-24, by two explorers
  of the recording)*. Blocks what the manual gives it for; the entry of the menu
  works. A programming error, two names for one message: the header sends `lanes`
  (`crates/clausters-gui/src/host/elements/multitrack/hand.rs:240`) and the owner
  waits for `show_lanes` (`src/multitrack/editor/gestures.rs:372`). Each side's test
  has its own word. Missing test: a press on the header carried to the owner, or the
  one constant both read, as the arming's.
  **Fixed 2026-12-25:** both sides read one constant (`SHOW_LANES_VERB`), as the
  arming's do.
- ✅ **A paste past the end of the take, on a channel after the first, writes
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
  **Fixed 2026-12-25:** each channel left out has a reader of its own of what is
  pasted. Test: `an_edit_of_a_channel_leaves_the_others_as_they_were`, with a
  part past the end.
- ✅ **A box's roll outlives its box, and an edit in it drops the redo that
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
  **Fixed 2026-12-25:** the user's answer: the roll closes with its box. A roll,
  or a page, over a sequence no region of its multitrack reads, in any take
  lane, is closed before anything else is asked of it, whatever took the box
  away (`Editing::left_by_their_boxes`, `App::close_left`). Test:
  `a_roll_closes_with_its_box`.
- ✅ **An effect removed leaves its curve, which the next one may take**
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
  **Fixed 2026-12-25:** the user's answer: the curve goes with its effect, in
  the same entry. In the document, a chain stated without an effect a curve
  drives is stated as the tracks or the master, whose landing drops the curve,
  so an undo brings both back (`effects::restated`, `drop_curves_left`). An id a
  mix snapshot or an older file's curve still names is not given to a new effect
  (`Multitrack::with_ids_of_its_own`). Tests:
  `an_effect_removed_takes_its_curves`, `a_new_effect_takes_no_id_still_named`
  and, in the application, `an_effect_removed_takes_its_curve_in_one_entry`.
- ✅ **A roll that lets its tune go empties the page beside it: the question**
  *(2026-12-24, exploring the history as a list)*. Met only where a script opens
  a roll and a page over one sequence: New, Open... and Close File in the roll
  empty the sequence both hold, and the page goes on drawing the tune. A design
  error. **The question:** whether the roll takes a sequence of its own and
  leaves the page's alone, or the page goes with it.
  **Fixed 2026-12-25:** the user chose that the page keeps the tune. The roll
  takes a sequence of its own (`leave_sequence`, `src/notes/editor.rs`), and
  only its own window leaves the order of the history (`leave_order`,
  `src/file.rs`), so the page goes on undoing what it holds. A window with
  nothing open walked the order another window had left selected: it selects
  none now (`Histories::select_nothing`), and no step of what it held reaches
  it. Test: `a_view_beside_a_roll_keeps_the_tune_it_lets_go_of`.
- ✅ **A wheel moved in an earlier pass of the loop is lost** *(2026-12-25, exploring
  the recording into a roll)*. Loses work. Steps (scene `notes_vel`): a range swept on
  the ruler, `key l`, `key r ctrl`, `play c1=20@0.2 c1=40@0.6 84@0.1:0.2`, `wait 3`,
  `key r ctrl` in the second pass: the note is there and no lane of the wheel. With
  the wheel alone the recording is refused with "nothing was played", which is false.
  A design error: `laid` (`src/notes/recorded.rs:101`) takes the pass the recording
  ends in, even when nothing moved in it, where the manual ("where the last pass
  moved it") and `docs/decisions/apps.md` read as well as the last pass that moved
  it, which loses nothing. A track of notes keeps each pass in a lane, by the code.
  Missing test: two passes with the wheel in the first alone, and the lane has it.
  **Fixed 2026-12-25:** each curve is taken from the last pass that moved it
  (`laid`, `src/notes/recorded.rs`). Test:
  `the_last_pass_that_moved_a_wheel_is_kept`.
- ✅ **A wheel recorded over a curve drawn by hand makes a second lane of the same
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
  **Fixed 2026-12-25:** whether a stream is a curve's is asked in one place
  (`Automation::is_over`, `crates/clausters-document/src/events.rs`), by the
  function and the channel as a number, and a curve that names no channel is
  every channel's; the menu that adds a curve asks the same. Test:
  `a_wheel_is_written_over_the_curve_drawn_for_it`.
- ✅ **The pressure of one key is recorded at another time** *(2026-12-25, checking
  the recording into a roll)*. A wrong result: in a sequence at 60 beats a minute a
  poly pressure sent 0.3 and 0.6 s into a note is at 0.6 and 1.2, after its end. A
  channel's bend and pressure are right. A programming error: `laid`
  (`src/notes/recorded.rs:75`) carries a note's start and length through the seconds
  and copies its curves as they are in the file the recording is read from, which has
  two beats a second. Missing test: the pressure of a key in a take laid into a
  sequence at one beat a second; the one of the recording runs at two, where the
  fault does not show.
  **Fixed 2026-12-25:** a note's curves go through the seconds as its start and
  its length do, and end with its pass. Test:
  `a_keys_pressure_is_laid_at_its_time`.
- ✅ **A new roll's own file is said to hold more than the roll writes**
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
  **Fixed 2026-12-25:** a sequence that states no tempo is written with the one
  it plays at, a beat a second (`EventSequence::tempo_played`), in a MIDI 1.0
  file and in a 2.0 one, so a roll at its default 60 opens again at 60 and a new
  roll's own file is written over whole. Tests:
  `a_new_rolls_own_file_is_written_over_whole` and, in
  `crates/clausters-document`,
  `a_sequence_with_no_tempo_is_written_with_the_one_it_plays_at`.
- ✅ **The tempo and the meters of a sequence are lost by its files and its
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
  **Fixed 2026-12-25:** a Standard MIDI File is written with its meters as Time
  Signatures and read with them, and so is a Clip File (`midi_meters` and
  `read_midi_meters`, `crates/clausters-document/src/events/counted.rs`), from
  both clients too; a meter that comes inside a bar cuts it short, and a merge
  over a file changes them there when they changed. A conversion keeps the
  meters, the bars of another length and the beat. The form opens on the first
  meter of the sequence, and accepted with it keeps them all. An MEI file has
  the tempo as marks with no text at the note or rest nearest to each change
  (`tempo_written`, `src/events/score.rs` there), which the manual says, with
  the ramp that is written as a step. Tests:
  `meters_go_through_files_and_conversions`,
  `the_form_keeps_the_meters_it_opens_on`, `a_pages_tempo_is_kept_in_its_file`,
  `markers_are_written_read_and_merged`.
- ✅ **The sustain pedal holds no note of the server's instruments** *(2026-12-25,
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
  **Fixed 2026-12-25:** each owner of a note's end holds its own, as the user
  decided. A `Voices` node keeps open the gate of a note let go under controller
  64, by its writer's source and channel, until the pedal is let go, the key is
  struck again or a stop releases it. What is played back is written by
  `clausters_editing::pedal`: a note that is a synth or a slot ends where the
  pedal ends it, and a node that holds its own notes, a plugin's, is sent the
  controller, which a lane's `/node_event` now says as the lane's own. A stop
  also tells a plugin that takes MIDI that the pedal is up, or it would have
  held every note after. A box lets the pedal go where it ends, the pass of a
  roll lasts as long as the pedal does, and a page's pedal lane begins let go,
  where its first press held everything before it. A channel bound to a GraphDef
  is still without a pedal, an entry of `crates/clausters-server/PLAN.md`.
- ✅ **A pedal held as the recording ends is never let go** *(2026-12-25, checking the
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
  **Fixed 2026-12-25:** the pedal alone is let go, as the user decided; a wheel
  stays where it was left. `Recording::file` ends a take with controller 64 let
  go on each channel it was down on, after the keys, and `laid`
  (`src/notes/recorded.rs`) takes a roll's lane back, where the pass ends, to
  the value it had there, so a pedal written before still holds and one that was
  up is up again. The file's own release counts as no move of the pedal, or a
  last pass that only held it would have been taken for the one that moved it.
  The decision is in `docs/decisions/time.md` ("What is held is part of the
  take").
- ✅ **A take under way is lost by a close, and an undo takes the edit before it**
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
  **Fixed 2026-12-25:** a take under way is unsaved work of its window from its
  first sample until it lands (`UnderWay`, told to the editor by the context). A
  save, a File entry that leaves the document and a close end the recording
  first, as a roll's already did, and what the question was answered with waits
  for the landing (`After`, `src/editing/multitrack_recording.rs`); a recording
  that does not land calls it off and the window stays. A quit waits the same
  way. A window whose client keeps its changes closes once the take has landed.
  A step of the history is refused between the end and the landing rather than
  taking the recording back, since the entry it would take back does not exist
  yet. A script's `close` and a frame already gone leave the files in `audio/`.
  A roll's recording under way counts as unsaved too, and is taken in when a
  script closes the roll.
- ✅ **A recording dropped with its file leaves its red span, in another multitrack
  too** *(2026-12-24, exploring the first recording of a new multitrack)*. Misleads:
  after the steps of the entry before, a press on the lane or a play draws a span
  being recorded with nothing armed, until another recording begins. After File >
  New it is drawn on the new multitrack's first track, since the ids start again. A
  programming error: `stop_multitrack` (`src/editing/multitrack_runs.rs:1682`) drops
  the recording and does not draw it gone, and `let_go_presentation`
  (`src/multitrack/editor/document.rs:427`) clears what is armed and not the
  recording. Missing test: after New, Open or Close over a recording, the
  `recording` prop is empty.
  **Fixed 2026-12-25:** `let_go_presentation` lets the span go with what is
  armed, and the turn that follows the recordings clears a span whose recording
  something else dropped. What a track of notes had taken is let go of in the
  engine too.
- ✅ **A recording with a pre-roll, or begun from a pause, lands too long and late**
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
  **Fixed 2026-12-25:** a stretch notes where its transport stood when it was
  asked for and is not taken as begun while the engine still says that place
  (`Stretch::stood`), for a roll's recording too. Stopped inside the pre-roll,
  nothing goes on the track, and the file stays in the sources.
- ✅ **A recording begun with a punch stops the transport at its end** *(2026-12-24,
  by two explorers of the recording)*. Against the manual, which has it play on
  after the punch, and against itself, since a recording begun while it plays does.
  Steps (scene `multitrack`): a punch, the selection let go, `key r ctrl`, and wait.
  A design error: the punch's end is given to the pass and not only to the recording
  (`src/editing/multitrack_recording.rs:290`). Missing test: past the punch's end it
  rolls, and the take has landed.
  **Fixed 2026-12-25:** the punch ends the recording and not the pass, which
  plays on to the end of the contents or of the punch, whichever is later.
- ✅ **A recording whose track is no longer armed is not ended by Record**
  *(2026-12-24, exploring the takes)*. Misleads: the track disarmed while it
  records, `Ctrl+R` is refused with "no track is armed", the round tool is dimmed
  and the recording goes on until the transport stops. An undo of "Add a track"
  while it records does the same. A programming error: the verb begins and ends, and
  only the beginning needs a track (`src/multitrack/editor/picture.rs:102`). **The
  question:** whether disarming ends the recording of that track. Missing test:
  armed, recording, disarmed: `record` is offered and ends it.
  **Fixed 2026-12-25:** Record ends the recording under way whatever is armed,
  and is offered while it rolls. Decided: letting a track go while it records
  does not end its recording, since what a recording writes on is settled as it
  begins; the arming says what the next one writes on.
- ✅ **A mono track records two channels: the question** *(2026-12-24, exploring the
  first recording of a new multitrack)*. A wrong result: "bass" shows one meter,
  armed too, and its recording is stereo, after which the track is. A track has the
  channels it states, two unless a script says otherwise, which `inputs_of`
  (`crates/clausters-document/src/multitrack/recording.rs:77`) reads, and those of
  its widest region, which it plays and meters. The manual's "as many as its
  channels" does not say which. **The question:** whether a track that names no
  inputs records as wide as it plays. With it, `record_inputs` in both clients says
  that empty records nothing, which is false. Missing test: `inputs_of` over a track
  of one mono region.
  **Fixed 2026-12-25:** a track that names no inputs records as wide as it plays
  (`inputs_of`), the width its strip has. The other reading, two channels summed
  on the way, would write a file the track does not show.
- ✅ **A track lets go of its arming and takes it again by itself** *(2026-12-24,
  exploring the first recording of a new multitrack)*. Misleads, and the next
  `Ctrl+R` records over a track that was protected: record safe on and off, frozen
  and unfrozen, or deleted and brought back by an undo, it is armed again. And the
  first `R` on a track made safe while armed is not refused but answered "off". A
  design error: `armed()` (`src/multitrack/editor/recording.rs:83`) leaves out what
  is not to be recorded on and the set behind it keeps it. Missing test: arm, safe,
  not safe: nothing armed; `R` over a safe track is refused.
  **Fixed 2026-12-25:** a track that can no longer be armed (safe, frozen, a
  bus) is disarmed at that turn, so it is not armed again as it is let go of.
- ✅ **The meter of an input stays where it was when the track is disarmed**
  *(2026-12-24, by most explorers of the recording)*. Misleads: the track seems to
  hear. Record safe and a freeze over an armed track do it too, and the next play
  clears it. A sibling of "What an effect takes away stays on its meter after a
  stop", in another place: `Recorder::hear`
  (`crates/clausters-editing/src/recorder.rs:237`) frees the input's node and fills
  no bus. A programming error. Missing test: an input no longer wanted leaves its
  meter's bus at 0.

  *Found 2026-12-25:* a track armed that is given an instrument, which makes it one of
  notes, does it too; what it records from then on is notes, as it should.
  **Fixed 2026-12-25:** the bus of an input no longer read is written with
  nought as it leaves (`Playback::hear`).
- ✅ **Record Inputs takes what it cannot do** *(2026-12-24, exploring the first
  recording of a new multitrack)*. `0` is taken as 1, beside a message that says
  "from 1" (`src/multitrack/editor/timeline_verbs.rs:838`), a programming error. `9`
  is taken with no word and the track arms with a dead meter, only Record saying
  that the device has none; `1,9` records input 1 alone and never says it
  (`inputs_of`, `crates/clausters-document/src/multitrack/recording.rs:84`). A
  document may name the inputs of another device, so that is said where the track is
  armed or recorded. Missing tests: `0` is refused; a recording that leaves an input
  out says it.
  **Fixed 2026-12-25:** a nought is refused as it is typed, and an input the
  device has not is said by the track's name and its number, as it is armed and
  as it is recorded. The others are recorded: a multitrack is taken to a smaller
  device and back, so the list itself is kept.
- ✅ **Small things the recording and the sources say wrong** *(2026-12-25, by the
  explorers)*. Misleads, little:
  - with no file open, Record is refused with "no track is armed" and not with "no file
    is open": the first reason given to a verb stands, and that one is asked before
    (`src/multitrack/editor/picture.rs:102` and `:211`). A programming error;
  - Sources lists no file of notes, one recorded among them, where the manual says "every
    file the multitrack holds": its rows are the takes' alone (`listed`,
    `src/multitrack/editor/sources_panel.rs:78`). A design error, or a sentence of the
    manual. Missing tests: the reason of Record in a multitrack closed; the rows of one
    that holds a sequence, as decided.
  **Fixed 2026-12-25:** with no file open that is the reason of every verb that
  needs one. The sources list the sequences too, marked as a take is when their
  file is missing or outside, placed by a drag and opened in the roll by a
  double click.
- ✅ **A press on the take that plays promotes it again** *(2026-12-25, exploring the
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
  **Fixed 2026-12-25:** a promote whose span the comp already reads the same is
  no edit, which the window says.
- ✅ **The browser of defs lists the metronome's click** *(2026-12-24, exploring
  tempo and recording together)*. Cosmetic: once the metronome has sounded, *All
  kinds* shows `metronome.click.2`. A programming error: the applications' own defs
  are left out by their prefixes (`defs`,
  `crates/clausters-app-engine/src/held.rs:117`) and the click's has another
  (`crates/clausters-core/src/graphs/metronome.rs:31`). Missing test
  (`tests/defs.rs` there): with the metronome played, the catalog has no def of the
  applications' own.
  **Fixed 2026-12-25:** what an application sends for its own wiring is told by
  its name in one place (`clausters_core::graphs::is_wiring`), the metronome's
  and the recorder's defs among it, and the catalog leaves it out.
- ✅ **An import that is refused leaves its file in the sources** *(2026-12-24,
  exploring the first recording of a new multitrack)*. Onto a folder or a bus' track
  it is refused, and the source stays, used by nothing, written in the file and
  shown at the next refresh. A programming error: the files are made sources before
  they are placed and the refusal takes nothing back (`place_import`,
  `src/editing/multitrack_imports.rs:331`). Missing test: an import onto a folder
  leaves the sources as they were.
  **Fixed 2026-12-25:** the placing is tried over a copy before anything is
  made, so a refusal comes before the file is copied, decoded or listed.
- ✅ **A box recorded and moved is written as a trim** *(2026-12-24, exploring the
  takes)*. The history says "Trim a clip" of a move, and the edit is a trim. A
  programming error, of the edit and not of its name: the lengths are compared
  within `f64::EPSILON` (`crates/clausters-document/src/multitrack/picture.rs:809`,
  and the start at 817), and the length of a region some seconds in, an end less a
  start, comes back with more rounding than that. Missing test: a region at
  9.0098958 s of 0.96 s, moved, reads as a `PlaceRegion`.
  **Fixed 2026-12-25:** a position, a length and a start said back by a view are
  compared within a nanosecond, which is their rounding, and not to the last
  bit.
- ✅ **A roll closed while it is armed leaves the MIDI input open** *(2026-12-25,
  checking the recording into a roll)*. Misleads: nothing of the program is armed and
  the desktop shows its port. Steps: `key r ctrl` in a roll, which arms it, a stop,
  File > Close; `Alt+A` before the close lets the port go. A programming error:
  `forget_roll` (`src/editing/roll_runs.rs:855`) keeps the member for the history,
  still armed, and `takes_midi` (`src/editing/multitrack_recording.rs:720`) asks
  every member. Against "The MIDI input is held ... by a track of notes or a roll
  armed or heard" (`docs/app-behavior.md`). Missing test: a roll armed and closed,
  and `takes_midi` is false.
  **Fixed 2026-12-25:** a roll that stays for the history with no window is let
  go of, by its close and by a script's, and only a recording of notes holds the
  MIDI input.
- ✅ **Arm is not in the roll's Transport menu, and nothing shows a roll armed**
  *(2026-12-25, exploring the recording into a roll)*. Misleads: the manual says
  "`Alt+A`, Transport menu", the status line says "Arm" for both ways, and a recording
  leaves the roll armed. A programming error: `transport::entries`
  (`src/transport.rs:161`) lists `record` and not `arm`, whose check
  `src/notes/editor.rs:796` already answers. Where the window shows it (the round
  tool, the title) is to be decided with "Nothing says which timebase a track has, or
  that it is armed or record safe". Missing test: every verb with a key is in a menu
  of its application.
  **Fixed 2026-12-25:** Arm is in the menu and in the transport row, after
  Record, with its check: `transport::ARM`, a switch where the window is what is
  armed. A multitrack arms its tracks, so there it stays in the Track menu and
  the headers.
- ✅ **A key pressed as a take lands may be refused** *(2026-12-24, exploring the
  takes)*. Rare: a second `Space` a moment after the one that stopped is refused
  with "the data changed since this edit". A design error: the landing changes the
  document with no gesture, and the check of what a message was made over
  (`crates/clausters-editing/src/conversation.rs:231`) is asked of the transport's
  verbs too, which name no data (`src/turn.rs:411` lists what is let through).
  Missing test: a `play` stamped before a landing is carried out.
  **Fixed 2026-12-25:** the verbs that move the transport name no data, so none
  of them is judged against the picture it was said over (`transport::moves`).
- ✅ **Nothing says which timebase a track has, or that it is armed or record safe**
  *(2026-12-24, exploring the tempo and the recording)*. Misleads: the entries of
  Timebase, of a track and of a box, *Arm for Recording* and *Record Safe* have no
  check, the inspector says no timebase, and the header of a safe track no more than
  another's, where a frozen one has its mark. A design error with one cause for the
  menus: `MultitrackEditor::actions` (`src/multitrack/editor/picture.rs:12`) says
  which is checked for some verbs and not for these, nor for the automation's modes;
  for the header, `recording_props` (`src/multitrack/editor/recording.rs:108`) sends
  nothing of it. Missing test: with a track held, the reading of each; none checked
  where the tracks held differ.
  **Fixed 2026-12-25:** the menus check the timebase, the arming, the record
  safe and the automation mode the tracks held share, and the boxes' timebase,
  none where they differ; a safe track has a padlock before its name (the
  `record_safe` prop), as a frozen one has its mark. *Fixed in time* on a box of
  a track on the beats is written, where it had been dropped as what a box is
  with nothing said, which on that track is the beats.
- ✅ **An `I` saved in a file is lit and sounds nothing: the question** *(2026-12-24,
  exploring the first recording of a new multitrack)*. Opened in a session where no
  input was used, the track has its `I` on and neither sound nor meter until some
  track is armed or a monitor changed; in one where an input was open, it sounds at
  once. By the rule of `docs/app-behavior.md` no window opens the input by itself.
  **The question:** whether the saved `I` waits and looks as if it did, or opens the
  input. (`wants_inputs` is asked only of a change,
  `src/editing/multitrack_runs.rs:1191`.)
  **Fixed 2026-12-25:** it waits, and looks as if it did: opening a file opens
  no microphone. The switch is lit as the one that is heard at times, its
  reading says to press it, and the press opens the input and leaves the track
  heard always, with no entry of the history (the `inputs_wait` prop).
- ✅ **What a recording and a tempo do in the cases nobody wrote: the questions**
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
  **Fixed 2026-12-25:** decided one by one. A pre-roll is as long as its bars,
  counted back from the place, as a pre-roll is everywhere (`Counts::before`).
  The last pass that reached the loop's end plays, and one stopped early is kept
  in its lane. Record goes on from a pause, as Play does. The curves of a track
  fixed on the beats move with its boxes, since they are drawn against them; the
  markers and the sections are of the multitrack and stay in time. Save As opens
  on the multitrack's own file, as the audio editor's does. The manual says that
  a held selection bounds a recording and that a window a script holds asks nothing, and that a
  press on the ruler puts the cursor where it falls.
- ✅ **A meter lands a bar early with the cursor on a bar, or the panel is left on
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
  **Fixed 2026-12-25:** `TempoMap::beat_on_sample` reads a sample as the beat
  drawn on it, and `Axis::beat` uses it; the change in hand is the one that was
  written. Tests: `a_beat_on_a_sample_is_the_line_it_was_put_on` and
  `a_meter_lands_on_the_bar_of_the_cursor`, in both editors.
- ✅ **A tempo change moved by its place lands on another bar** *(2026-12-24,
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
  **Fixed 2026-12-25:** a bar typed is read as a bar, through the meters and not
  the tempo; on a ruler of time the change goes to the beat that stands at that
  time once it is moved. Test: `a_tempo_goes_to_the_bar_typed`.
- ✅ **A tempo moved onto the first one erases it** *(2026-12-24, exploring the tempo
  of a multitrack)*. Loses the change, which one undo brings back: 40 at 1:1 and 80
  at 3:1, the second moved to 1:1, and only 80 is left; the status line says "At
  1:1.000". The manual says that the first one stays, and the code holds to it only
  where the first is the one moved: `with_tempo` drops whatever stands at the place
  (`crates/clausters-document/src/multitrack/counted.rs:105`). **The question:**
  what a change moved onto another's place does anywhere else, which is written
  nowhere: replaces it and says so, or is refused. Missing test: a tempo moved to
  beat 0.
  **Fixed 2026-12-25:** a change of the tempo or the meter moved where another
  of its kind stands is refused and the status line says so: a refusal loses
  nothing, where a replacement would lose a change without a word. The same for
  the first and for any other. Tests in `multitrack/counted.rs`.
- ✅ **Boxes a tempo moves are not settled: no crossfade, and their curves stay**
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
  **Fixed 2026-12-25:** `retempo` takes the policies, carries the curves under
  the boxes and crossfades what it brings together. Under the policy that
  replaces, it cuts nothing: nobody put one box over the other. `area::follow`
  takes every span before it puts one down, so boxes that move together do not
  lose their curves to each other. Tests:
  `boxes_a_tempo_makes_overlap_are_crossfaded` and
  `the_curves_under_the_boxes_a_tempo_moves_follow`.
- ✅ **After a tempo change the roll's cursor is in two places** *(2026-12-24,
  exploring the tempo of a roll)*. A wrong result: the clock and the line keep the
  sample and the editor the beat, so what is done at the cursor lands elsewhere.
  Steps (scene `notes`): the clock to bar 3, then 60 to 92: the clock says 4:1.267,
  and *Meter* writes at 3:1. A play and a stop bring the clock back and leave the
  line. A programming error: `roll_update` (`src/editing/roll_runs.rs:764`) hands
  the notes over again and does not locate a stopped transport at the cursor's beat.
  Missing test: the cursor at beat 8, a tempo changed, the transport is at beat 8.
  **Fixed 2026-12-25:** `NotesPlayback::stands` keeps the cursor on its beat, in
  the transport, the line and the editor. Tests:
  `a_cursor_stands_on_its_beat_when_the_tempo_changes` and
  `a_tempo_changed_keeps_a_rolls_cursor_on_its_beat`.
- ✅ **Tempos typed one after another are one step of the history** *(2026-12-24,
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
  **Fixed 2026-12-25:** the panel's fields are parameters of the window, so what
  is typed has its ends told as in the inspectors. Tests:
  `a_tempo_typed_is_one_entry` and
  `a_tempo_typed_is_an_entry_and_the_cursor_keeps_its_beat`.
- ✅ **The numbers of the tempo's panel are not the ones typed or held**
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
  **Fixed 2026-12-25:** a place is written by the beats of its bar; a `number`
  field with `exact` takes the figure typed, its step being its arrows' alone;
  the ramp is dimmed on the last tempo, in both editors. Tests:
  `a_place_is_written_by_the_beats_of_its_bar`,
  `an_exact_field_takes_the_figure_typed` and
  `the_last_tempo_has_none_to_ramp_to`.
- ✅ **The tempo's panel beside another loses its list and is drawn over it**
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
  **Fixed 2026-12-25:** the panel scrolls and its list keeps a height of its
  own. Test:
  `the_tempos_panel_beside_another_keeps_its_list_and_the_window_its_width`, in
  the host.
- ✅ **A note written where a tempo mark stands takes the mark away** *(2026-12-24,
  exploring the tempo of a score)*. Loses the mark and the tempo of the score, which
  plays at 120. Steps (scene `score_new`): New, bar 1 pressed, a tempo `Andante 60`
  from the Text palette, then `key n`, `key c`. A tempo set before the music is
  always lost. A design error: a control is said to stand at a point of the music
  (`Control` in `crates/clausters-notation/src/model.rs`) and is held by the id of
  an item, writing a note makes another item, and `prune_spanners` drops what is on
  the one that went (`src/edit.rs:132`, `tuplet.rs:569` there). By the code the
  other texts and the rehearsal marks go the same way. Missing test: a tempo on a
  measure's rest, a note entered there: the mark is on the note.
  **Fixed 2026-12-25:** what replaces items keeps what is written at their
  points (`operators::points` and `settle_points`): note entry, a paste, a value
  changed and a tuplet undone. One of a kind already there is the one that
  stays. Test: `a_mark_at_a_point_stays_when_its_item_is_written_over`.
- ✅ **The score's meters: six in the menu, and a selection that outlives one**
  *(2026-12-24, exploring the tempo of a score)*. No hand can write 7/8 on a page:
  the menu has 2/4 to 12/8 (`src/score/menu.rs:183`) and there is neither the entry
  of the palette nor the dialog the plan gives the meter, while a roll in notation
  sends its reader there and a script may write any. A gap. And a bar selected
  before a change of its meter keeps the notes it had: four said and transposed
  where the bar highlighted holds two. A programming error: `let_go_measures`
  (`src/score/editor.rs:2343`) runs for measures inserted or taken away and not for
  a meter. Missing test: a measure selected, `set_meter`: the selection is its notes
  now, or none.
  **Fixed 2026-12-25:** *Other...* in the menu and an entry of the Measures
  palette open a field that takes any meter, read by the rule the roll's reading
  form uses (`forms::meter`); a measure selected is selected again with the
  notes its new meter gives it, and an undo that counts the bars anew lets it
  go. Test: `a_meter_changed_leaves_the_bar_selected_with_its_notes`.
- ✅ **A fill of exactly what is missing does nothing, and says it did**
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
  **Fixed 2026-12-25:** in the core and not by widening the region in the
  application: a fill over every frequency takes the samples of the stretch as
  unknown, and those beside it stay as they were to the bit. Selected at its
  edges, a dropout or a click of 10 or 40 ms is filled within 0.2 dB of what was
  there. The manual says how much to take in and when a long window helps. Test:
  `a_gap_no_wider_than_what_is_missing_is_filled`.
- ✅ **The whole take is heard as the next region is drawn, with Hear Region Alone on**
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
  **Fixed 2026-12-25:** what is heard alone stays while the hand sweeps the next
  region, and a click, which selects nothing, lets go of it as the button comes
  up. Test: `a_region_heard_alone_is_followed_as_it_is_let_go`.
- ✅ **The panel's Hear Region Alone is not dimmed with no region to hear** *(2026-12-25,
  exploring a region heard alone)*. Cosmetic: its entry in the Process menu is dimmed and
  the switch of Spectral edit is not, and refuses. A programming error: the toggle is made
  with its value and no state (`src/audio/spectral.rs:191`). Missing test: the switch is
  dimmed whenever its entry is.
  **Fixed 2026-12-25:** the switch and its entry ask one thing (`hearable`), and
  the panel is told when it moves.
- ✅ **A gain curve not applied does not follow a cut or a paste** *(2026-12-25, checking
  the audio editor whole)*. A wrong result: after a stretch before its points is
  deleted, the curve stands at the same clock time, over other sound, with its last
  point past the end of the take, and bending a segment then brings that point back and
  changes another. Steps (scene `audio_studio`): Process > Gain Envelope, a point added
  and drawn down, the entry again to put the curve away, a stretch before the point
  selected, Delete, the curve shown. A design error: what moves the markers with the
  time (`src/audio/editor/gestures.rs:225`) does not ask the curve, and no document says
  what becomes of it. A paste does the same, by the code. Missing test: a cut before a
  point brings it earlier, a paste takes it later, and an undo puts it back.
  **Fixed 2026-12-25:** the curve is spliced with the time, by the function the
  multitrack's automation uses, in the same entry; one still flat stays flat and
  as long as the take. Test: `the_gain_curve_follows_a_cut_and_a_paste`.
- ✅ **A region processed in a file of its own and mixed back lands a window late**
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
  **Fixed 2026-12-25:** the take keeps where a block that leads was pasted and
  how much of it comes before what was copied (`parts::Lead`), and a copy from
  its first frame on says it again. Over a process done in place it was
  preferred since the sound between the two stays in the reader's hands and the
  clipboard already says it. An edit that takes the block's beginning lets go of
  it. Test: `a_copy_of_a_paste_that_leads_leads_as_much`.
- ✅ **A mono track fills every channel of a surround master, and its pan does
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
  **Fixed 2026-12-25:** it is panned over the front pair by the law, and nothing
  is on the others; the pan of a strip past stereo is dimmed
  (`docs/decisions/apps.md`). Tests:
  `a_mono_track_is_panned_over_the_front_pair_of_a_surround_master`,
  `a_master_of_four_channels_plays_a_stereo_and_a_mono_track`.
- ✅ **The loudness range goes on after a stop** *(2026-12-24, exploring the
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
  **Fixed 2026-12-25:** the integrated reading and the range take only what
  sounds while the transport rolls (`Lufs` has a `gate`), a play starts them
  again and a pass resumed goes on with them. Test:
  `the_masters_integrated_loudness_starts_again_with_each_play`.
- ✅ **What an effect still had to sound is heard in the next play**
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
  **Fixed 2026-12-25:** a play that is not the end of a pause resets what the
  transport governs, a plugin included (`Cmd::TransportReset`;
  `docs/decisions/apps.md`). Tests:
  `a_tail_is_heard_after_a_pause_and_not_in_the_next_play`,
  `a_plugin_reset_while_frozen_is_silent_when_it_goes_on`.
- ✅ **What an effect takes away stays on its meter after a stop** *(2026-12-24,
  exploring the mix and the audio editor's processes)*. Misleads: it reads -20.3 dB
  over silence, on a track of the multitrack and in the audio editor. Steps (scene
  `multitrack_studio`): a compressor on "tone", play over "comp", stop. A
  programming error in two places: `MultitrackPlayback::zeroed`
  (`crates/clausters-editing/src/playback.rs:624`) fills the meters' buses and not
  the reductions', and the audio editor's playback
  (`crates/clausters-editing/src/audio_playback.rs:514`) fills none. Missing test,
  in both: a stop and a pause fill the bus an effect says its reduction on.
  **Fixed 2026-12-25:** a stop and a pause zero the buses the effects say their
  reduction on, in the multitrack and in the audio editor.
- ✅ **A sound file that changed is drawn, and measured, as it was**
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
  **Fixed 2026-12-25:** a design error, with one programming error in the host.
  A box follows its source's file, since a freeze, a render and opening again
  already gave the new samples and a box that keeps the old ones would need a
  copy nobody asked for. A file has a version (`platform::files::version`, from
  its length and its date), which the takes, the audio editor's sources and the
  lists on the wire carry. The host lets go of what it read of a file when a
  list names another version, and opens it anew when it looks at it again; the
  engine's headers are read once a version, and its reader opens the file again
  for another. The multitrack reads its changed takes again when its window
  comes back and before a script plays or measures, deletes the peaks of the
  file before and measures them, and hands the engine the tracks that read them;
  the statistics are kept by version. At the open, peaks older than their file
  or of another length are measured again. Tests:
  `a_take_changed_on_disk_is_read_again_when_the_window_comes_back`,
  `peaks_of_the_file_before_are_measured_again_at_the_open`,
  `a_file_replaced_is_answered_by_what_is_there_now`,
  `a_take_handed_over_again_reads_the_file_that_is_there`,
  `a_file_replaced_is_another_version`.
- ✅ **A page over a sequence writes its triplets as chords of eighths, and no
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
  **Fixed 2026-12-25:** the page takes what the form would open with, and both
  have it from the reading (`Transcription::tuplets_of`, which was the form's
  own rule). A reading that states no `tuplets` takes the fewest that hold the
  notes of the beats something was written in, and reads them only in the beats
  whose notes are on them exactly, so one note moved off the grid by hand does
  not take the triplets of the rest of the page away. A sequence with most of
  its beats on no grid was played, and has none unless they are asked for. No
  field was added to a panel: the notes say it, and Convert to Notation... is
  where another answer is given. A conversion leaves the tuplets it found out of
  the copy's reading, as it does the meter. Tests:
  `a_triplet_is_read_where_it_is_asked_for_or_written`,
  `the_form_offers_the_tuplets_the_notes_lie_on`,
  `a_conversion_states_the_tuplets_the_notes_do_not_say`.
- ✅ **A note alone on its beat may be written as part of a tuplet by its end
  alone** *(2026-12-24, exploring the tuplets of a conversion)*. Steps (scene
  `notes_played`): convert with `Eighth` and `Triplets`: the lone notes at 1:2,
  1:4, 2:3 and 2:4 are written 1/12. It works as decided (`grids`,
  `transcription.rs:378`, weighs an end at a quarter of an onset). **The
  question:** whether a beat whose onsets the plain values place exactly may
  become a tuplet by its ends, which are played far less exactly than its
  onsets.
  **Fixed 2026-12-25:** it may not. A tuplet no value states has to fit the
  onsets of its beat clearly better by themselves, and the ends still weigh in
  which one it is: an onset says where a hand meant a note, and an end is let go
  of far less exactly. An end that is on the tuplet exactly was written there
  and still makes one. Test: `a_note_alone_on_its_beat_is_no_tuplet`.
- ✅ **The roll and the page disagree on how loud a note with only an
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
  **Fixed 2026-12-25:** the roll goes on showing 127 times the amplitude, which
  is what the note sounds, and writes a change to such a note as an amplitude.
  The wrong result was that it added a velocity, which the page reads on the
  keyboard's scale: a note made louder became a softer dynamic, and a copy
  another one. A note made or pasted among notes that state only amplitudes
  states one too. Showing an amplitude by the dynamics' table was the other way,
  and it would have made the velocity lane say 80 for a note that sounds at 0.1
  beside one that says 80 and sounds at 0.63. The manual says why the two
  windows give two numbers. Test: `a_level_is_written_as_the_note_states_it`.
- ✅ **A page converted from a roll sounds lengths it does not show: the
  question** *(2026-12-24, exploring the tuplets of a conversion)*. "What it
  sounds follows from what is written", says `crates/clausters-editor/docs/notes.md`,
  and a copy keeps the lengths that were played (0.75 of a beat for a quarter,
  scene `notes`) with nothing on the page that says so, while its file, opened
  again, sounds them whole ("A sounding length is not written onto the page",
  `docs/decisions/notation.md`). **The question:** whether the copy says that its
  lengths are not the page's, or the save does, or the conversion leaves them
  out.
  **Fixed 2026-12-25:** the conversion leaves them out. A page's rule is that
  what it sounds follows from what is written, its file already sounded so, and
  the original keeps every length, since a conversion is a copy. Saying it in a
  message would have left two pages that look the same and sound otherwise.
  Test: `a_page_converted_sounds_what_is_written_on_it`.
- ✅ **A cut inside a note ends it, and two texts say a cut is not heard**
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
  **Fixed 2026-12-25:** a note ends at the cut, and both texts say so. A box
  plays the notes that start in it, whatever stands before it, and that is what
  keeps a box moved away from its other half from playing a note that nobody
  sees begin in it; carrying a note through would make what a box plays depend
  on its neighbour. The pieces joined have the note whole. The test of what a
  box places (`a_box_over_a_sequence_places_what_it_plays`) has the cut.
- ✅ **A muted box and its crossfade: the question** *(2026-12-24, fixing the
  crossfades that outlived their overlap)*. A muted box crosses nobody
  (`TakeLane::crossfaded`), so the box it crossed goes on fading into silence
  after a mute, until the next edit of the track takes the crossfade away, and
  then an unmute does not bring it back. **The question:** either a mute writes
  no fades and no later edit does for it (the crossfade stays while the boxes
  overlap, muted or not, and an unmute sounds as before), or a mute takes the
  crossfade away at once and an unmute makes it again. The first loses nothing
  and leaves the fade heard; the second is heard right and rewrites the fades'
  shapes unless they are kept somewhere.
  **Fixed 2026-12-25:** neither: the crossfade stays written in the two boxes
  and is heard only while both sound. The lane's edges, which the player, the
  picture and the lists all read (`TakeLane::edges`), give the default one where
  every neighbour on that side is muted, so a mute is heard right at once, an
  unmute gives the crossfade back with its shape, and no edit in between takes
  it away. An overlap made over a muted box is crossfaded as any other. A mute
  draws its neighbours' fades again. Test:
  `a_crossfade_with_a_muted_region_is_not_heard`.
- ✅ **What a snapshot keeps of a send: the question** *(2026-12-24, fixing what
  it kept of an instrument)*. A send's level, pan and mute are kept, and the
  manual now says those three; its tap, a track's output and a meter's point are
  not. **The question:** whether they are values of the mix, which a recall
  would put back, or the routing, which it leaves as it is now.
  **Fixed 2026-12-25:** they are the routing, and a recall leaves them as they
  are now. A snapshot is for comparing two balances over one session, and one
  that moved an output or a tap would change what the balance is of; a bus that
  is gone could not be put back either. The manual and `docs/app-behavior.md`
  say so. Nothing in the code changed.
- ✅ **A box cut under another comes over it, and `layer` says what neither the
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
  **Fixed 2026-12-25:** Layer sums what is under a box, which is what was always
  heard, and the manual and the field's doc now say so: hiding it would silence
  takes in every session that has an overlap, and Replace is there for who wants
  that. The boxes are drawn back to front by `layer`, and on one layer by where
  they start (`TakeLane::stacked`), and a cut keeps the stack: the layers of the
  boxes over the one cut are raised as far as its later piece takes
  (`TakeLane::keep_stack`), whether a split, an area or a script made it. Test:
  `a_cut_changes_nobodys_place_in_the_stack`.
- ✅ **A return deleted leaves its bus and the sends to it: the question**
  *(2026-12-24, exploring a track's output)*. Misleads. The track of a return
  deleted leaves the sends to its bus, with nothing playing it, and no verb of
  the window or of a client takes a bus away. A group deleted takes its own
  with it unless something else uses it (`routing::sum_off`), which is no answer
  for a return, whose sends are its reason to be. **The question:** when a
  return is deleted, whether its bus and the sends to it go with it, or the bus
  stays and has a delete of its own.
  **Fixed 2026-12-25:** A bus goes with the last thing that listens to it, a
  return's as a group's, and the sends to it go too: with nothing playing the
  bus they were heard by nobody, and an undo gives all of it back. A track whose
  output was the bus goes to its parent. One rule, `routing::leave_unheard`, in
  place of the group's `sum_off`; a bus something else is fed by or listens to
  stays. Test: `a_group_deleted_leaves_no_bus_that_nothing_uses`.
- ✅ **A sidechain leaves its bus and its send behind** *(2026-12-24, exploring
  the mix)*. Misleads. Steps (scene `multitrack_studio`): a compressor's Sidechain
  put on a track, on another, on Its own input: both "Sidechain ..." buses stay,
  each with its send, in the grid and in the file. With the track it listens to
  deleted, the compressor goes on naming a bus nothing feeds, and nothing says so.
  A design error: `sidechain_fed` (`src/multitrack/editor/effects_panel.rs`) makes
  them and takes none away, as `routing::sum_off` does for a group. To settle with
  "A return deleted leaves its bus and the sends to it: the question". Missing
  test: a sidechain set, changed and taken off leaves the buses and sends it began
  with.
  **Fixed 2026-12-25:** The same rule (`routing::leave_unheard`), run over every
  change of a chain: the bus goes with the effect that listened to it, but only
  one made for that, which at most one send writes and before its fader; a bus
  several tracks were sent to by hand is not the effect's to take. With the
  track it listens to deleted the effect keeps its bus, since its own input
  would be another sound, and the list says "nothing feeds it". Test:
  `a_track_feeds_a_sidechain_by_a_send_of_one_edit`.
- ✅ **What the grid's Master cell takes away is said nowhere** *(2026-12-24,
  exploring a track's output)*. Steps (scene `multitrack`): "bass" with its
  output on a bus, its Master cell turned on in the routing grid: the bus's cell
  goes dark and the status line says "bass to Master on", and the bus's cell
  pressed again makes a send and not the output. It works as decided (a track
  has one output, and a bus's cell turned on adds a send). **The question:** the
  manual and the status line say that the output left the bus, or the bus stays
  as a send.
  **Fixed 2026-12-25:** The bus stays, as a send at unity after the fader: in a
  grid of cells a press on one that turns another off is what misled, and the
  bus is still played what it was. The group's cell and the master's are still
  one or the other, as decided, being the two places a track is summed. Test:
  `the_routing_is_edited_by_the_mixer_and_by_a_script`.
- ✅ **An instrument is inserted as an effect, and what says it is not heard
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
  **Fixed 2026-12-25:** The kind of the def chosen decides, and not the filter:
  over a track of notes an instrument is set, and any other chain refuses it and
  says why, in the window and to a script (`Effects::refuses`). The sentence
  under a chain that has one from before names the case. Test:
  `an_instrument_is_set_or_refused_and_never_inserted`.
- ✅ **`Alt+R` closes the routing grid when it is behind the mixer**
  *(2026-12-24, exploring the mixer's strip whole)*. Steps: `Alt+M`, `Alt+R`, the
  Mixer's tab clicked, `Alt+R`: the grid's tab goes, and a second press shows it.
  The verb switches between shown and hidden (`Asked::of`, `src/panels.rs:124`),
  and a tab behind another counts as shown; nothing decides it. **The
  question:** whether the first press brings it to the front, and only one in
  front is hidden, for which the application has to know what the dock knows.
  **Fixed 2026-12-25:** The first press brings it to the front and only one in
  front is hidden. The host does it (`gestures/dock.rs`, `brought`), since which
  tab is in front is its own, for every application's panels and for a script's
  `show_panel` too; the application, for whom the panel is shown either way,
  hears nothing. Test: `the_multitrack_s_panels_and_band_by_hand`.
- ✅ **The history's "saved" never leaves Start** *(2026-12-24, by most of the
  explorers)*. Misleads, in the four applications: after a save the title loses
  its star and the list goes on saying that the state saved is the first; after a
  Save As a row that says "saved" has the star. `history_state` tells a script the
  same. Steps (scene `audio`): a Reverse, `key s ctrl`, View > History. A
  programming error: no application calls `History::mark_saved`
  (`crates/clausters-document/src/history.rs:959`), and a history is made saved at
  0; the test of `src/history_list.rs` calls it by itself. To settle in the fix:
  an order over several documents has one mark and cannot say which was saved.
  Missing test: in each application, an edit and a save, and the row that says it.
  **Fixed 2026-12-25:** Marked where each application confirms that its file was
  written, with the state the order stands at then, and with none when an edit
  was made meanwhile, since the file holds a state nobody counted. An order over
  several documents keeps a mark for each that is kept in a file of its own
  (`History::mark_saved_of`), so a window says of its own file and not of the
  one saved last; a document with no file says no state, where it said Start.
  Test: `saves_of_different_applications_land_each_on_its_own`.
- ✅ **With the effects' panel open, the menu of a box or a track does not open,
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
  **Fixed 2026-12-25:** What the hand holds corrects the panels that show it and
  composes no window: the effects' panel's choice is told the chains there are,
  and the arrangement's panel, which had the same error over the track held, is
  told its take lanes. Test: `a_box_held_corrects_the_panels_that_follow_it`.
- ✅ **An undo or a redo of a process drops the selection** *(2026-12-24,
  exploring the audio editor's processes)*. An extra step each time, in the round
  a process is tried by: apply, undo, adjust, apply. Steps (scene `audio`): a
  range, Reverse, `key z ctrl`: the length goes to 0. A design error: an entry
  keeps the cursor and no selection (`placed`, `src/audio/editor/gestures.rs:31`),
  and the step clears it. The rule (`docs/app-behavior.md`, "An undo puts the
  cursor back") is written of a paste, which moves the frames; a process moves
  none, and an applied gain curve keeps the selection. Missing test: select,
  reverse, undo, redo, and the selection is the same; a cut still leaves none.
  **Fixed 2026-12-25:** Each half of an entry says the stretch selected beside
  the cursor, where the edit moved no frames and left it selected, and a step
  puts both back. A mix and a gain curve are the same; a cut and a paste say
  none. Test: `a_step_over_an_edit_that_moves_nothing_keeps_the_selection`.
- ✅ **A track frozen says nothing in the effects' panel until it is drawn again**
  *(2026-12-24, exploring the effects between two applications)*. Misleads; the
  manual says its chain says *Frozen*. Steps (scene `multitrack_studio`): the
  panel on "tone" with an echo, Freeze from its menu. A programming error: the
  notice is added when the panel is composed, and a render that lands
  (`src/editing/multitrack_renders.rs`, about 195) composes nothing. Missing test:
  `a_frozen_track_unfreezes_at_once` composes the window itself, and should ask it
  of what the landing answers.
  **Fixed 2026-12-25:** A render landed is held to the rule every other turn is:
  a panel whose rows moved is composed again (`compose_moved`), which the
  landing alone skipped. Test: `a_frozen_track_unfreezes_at_once` asks it of the
  landing.
- ✅ **"Used" in Sources is not counted again after an undo** *(2026-12-24, found
  by a verifier)*. A wrong figure. Steps (scene `multitrack_new`): two files
  imported, Sources shown, `key z ctrl`: no box is left and the row says 1. A
  programming error: `sources_said` is called after an import, a placement, a
  measure and a render, and after no other edit; a box deleted or duplicated
  should be the same, from the source. Missing test: the effects of the undo set
  the list with 0.
  **Fixed 2026-12-25:** The list is among the panels an edit corrects, whichever
  edit it was, and is told where what it says moved: the boxes that read a
  source, and how long a sequence is, which an edit in its roll did not say
  either. Test: `a_source_s_boxes_are_counted_after_every_edit`.
- ✅ **A page over a sequence offers a Save that is always refused** *(2026-12-24,
  exploring the history as a list)*. Misleads: Save As refuses after a name was
  chosen. Steps (scene `notes`): `window 1049809`, `key s ctrl+shift`, a path,
  `key Return`. A programming error: the menu leaves out New, Open... and Close
  File for such a page and keeps the saves (`src/score/menu.rs`, about 520), and
  the editor asks `no_file` for the first ones only (`src/score/editor.rs:475`).
  Missing test: the menu has neither save, and `save_as` opens no form. With it, a
  sentence of the manual (`notes.md`): a roll "opened beside another window over
  the same sequence" has no file verbs is said of the window opened second.
  **Fixed 2026-12-25:** The menu of such a page has neither save, its keys are
  refused with why and Save As puts up no form. The manual says whose the file
  is: the first of two windows over one sequence keeps it, and the second is a
  view. Test: `an_edit_on_the_page_of_a_sequence_is_an_edit_of_the_sequence`.
- ✅ **The history's entries do not say what was done** *(2026-12-24, by most of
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
  **Fixed 2026-12-25:** Each application names an entry by what was done, in its
  menus' words. The multitrack's `named` reads a split from the pieces its take
  lane gains, a fade before the curve said beside it, one track moved from
  several, and says a mute or a bypass put on and taken off apart; an effect's
  entry says the effect and the control (`effects::done`), a field of the boxes
  held says the field, an import the file. The gain curve says a point added,
  moved, removed or bent and a reset; the page says what a mark's verb took off,
  from the operations it planned. *In* names a box's notes as the multitrack
  does. The word is "box", the manual's, in every entry and in the rule's
  example: one thing has one name on the screen.
- ✅ **The audio editor's history names some edits by their verb** *(2026-12-25, by
  two explorers)*. Cosmetic: "Spectral_attenuate", "Spectral_boost",
  "Spectral_erase" and "Spectral_fill", the brush's strokes among them, "Mix" for
  Paste Mixed and "Process" for Apply Process. A programming error: the entry's label
  is the verb's id (`src/audio/editor/region.rs:315`, `gestures.rs:678`,
  `process.rs:114`) and `src/history_list.rs:107` makes its first letter a capital,
  where `verbs::label` has the menu's words. An edit of some channels does not say
  which, which is of "The history's entries do not say what was done". Missing test:
  no label an audio verb records has an underscore, and each is its verb's.
  **Fixed 2026-12-25:** An audio entry takes its verb's words from the verb
  table (`gestures::said`), Apply Process says its effects, and an edit of the
  channels chosen says which.
- ✅ **The panel of a process: a button lit that refuses, and values cut**
  *(2026-12-24, exploring the audio editor's processes and the mix)*. Cosmetic.
  Apply is drawn as available with an empty list or a flat curve, which the menu
  greys (`src/audio/editor/in_hand.rs:186` gives its buttons no `enabled`). An
  effect's values lose their end and with it the unit ("-6.71...", "Cur..."), at
  any width of the panel: `text_width` (`src/effects.rs:140`) measures the text at
  four points of the range, whole numbers in a range of -18 to 18 dB. The chain's
  list cuts its second row. Missing tests: Apply is enabled where the menu's entry
  is; `a_value_has_room_for_the_longest_of_its_range` over a range in decibels,
  and "Curve".
  **Fixed 2026-12-25:** Apply, Reset and Cancel of the panel are tools over the
  menu's verbs, as the button that keeps a panel's settings is, so the host
  greys each with the reading its entry has. A value's room is read over its
  range at values a hand lands on, in the range and in its octaves, at the width
  a character takes. The chain's list is as tall as its rows (`fit`), two at
  least.
- ✅ **No curve over an instrument's control** *(2026-12-24, exploring a track's
  instrument)*. A curve drives any control of an effect, the instrument is an
  effect in the document, and no menu offers its controls (`fx_ports`,
  `src/multitrack/editor/effects_panel.rs:109`, walks the chain alone). **To
  settle:** what a curve does to a synth's def, made for each note (the value as
  the note starts, or a control mapped while it sounds), and to a plugin, which
  is one node; and what a note that says that control does over it. The entry on
  a curve's range comes before it.
  **Fixed 2026-12-25:** The menu offers the controls of the track's instrument
  beside its effects'. A plugin is one node, so the curve is mapped on it as on
  an effect. A def made for each note has the curve go with each box, as a curve
  of the box's own sequence does, and reach the notes the instrument plays while
  they sound: a value read as the note starts would leave a long note standing
  under a curve that moves. A note that says the control follows the curve too,
  since under a curve nobody else's value is heard; a curve of the note or of
  its sequence is nearer and wins. The panel's control follows the curve and is
  disabled, a hand being heard in no note. Another instrument takes the old
  one's curves away with it.
- ✅ **A curve over an exponential control is drawn on a straight scale**
  *(2026-12-24, giving a curve its control's range)*. The panel's slider of a
  frequency turns exponentially, and the lane of a curve over it runs straight
  from 100 to 10000, so the octaves a hand works in are the lowest tenth of the
  lane. The `bpf` view has an exponential display scale and the multitrack's
  lanes have none. What is to be decided with it is how a straight segment
  sounds: the server's curve goes straight in the control's own unit, so on an
  exponential lane that segment is drawn bent, or is written with the
  exponential shape.
  **Fixed 2026-12-25:** A curve keeps beside its range that it turns
  exponentially, and its lane is drawn so (`warps`). A segment stays straight in
  the control's own unit, as it sounds, and is drawn bent on such a lane: it is
  what a volume's curve does on the fader's scale, and what is drawn goes on
  being what is heard. A segment that is to run evenly over the octaves is given
  the exponential shape.
- ✅ **A file imported twice is two sources: the question** *(2026-12-24,
  exploring the files heard before they are opened)*. Steps (scene
  `multitrack_new`): one file imported twice: two rows of the same name, each Used
  1, and two sources over one path in the file saved. `fresh`
  (`src/multitrack/import.rs:189`) looks for none. The sources of an import undone
  stay for the redo, as decided, and a save writes them too, which nothing states.
  **The question:** whether an import finds the source its path already has, and
  whether a save leaves out what no box and no redo of a reopened file can use.
  **Fixed 2026-12-25:** **Decided: one source**: an import reads a sound file
  where it is through the source its path already has, in one import or in
  several, and a copy stays a file of its own. A save writes the list of sources
  as the window shows it, the ones an undo left on no track among them, which is
  now said in `docs/app-behavior.md`.
- ✅ **A group's comment cannot be written by holding its header: the question**
  *(2026-12-24, exploring the list of the tracks)*. Two rules that meet: a press on
  a group's header holds it with every track it holds, and the inspector's comment
  takes one track. The group's row in the list holds it alone, and there the field
  works. **The question:** whether a group held with only its own is read as that
  group (`commented`, `src/multitrack/editor/comment.rs:28`).
  **Fixed 2026-12-25:** **Decided: a group held with only what it holds is read
  as that group** (`commented`), so the field is its own after a press on its
  header.
- ✅ **Freeze over several tracks held freezes one: the question** *(2026-12-24,
  exploring the effects between two applications)*. Its entry in a track's menu
  names the track under the pointer (`crates/clausters-gui/src/host/elements/multitrack/context.rs:394`),
  while Delete in the same menu takes every track held. `docs/app-behavior.md` has
  a rule for each. **The question:** which entries of that menu act on all that is
  held.
  **Fixed 2026-12-25:** **Decided: every track held**, as Delete, where the menu
  is over one of them; the entries about one track (its name, its curves, its
  place) stay that track's. The document's rules take several tracks
  (`render::to_freeze`, `render::unfreeze`), each once, and the Process menu's
  two entries act on all the hand holds too.
- ✅ **Import says nothing of how a file is brought in while the multitrack has no
  file** *(2026-12-24, exploring the files heard before they are opened)*. As
  decided, an untitled multitrack skips the form and reads the files where they
  are; the manual ("Bringing files in", `multitrack.md`) says that it always asks.
  With it, *In the sources only* needs no folder and cannot be chosen there
  (`import_answered`, `src/multitrack/editor/files.rs:250`). The manual is to say
  it, or the form to open with what it can offer.
  **Fixed 2026-12-25:** **Decided: the manual says it.** The form asks where the
  files are kept, which has one answer with no folder, and what it could still
  ask, a file on no track, is a drop on the list of sources.
- ✅ **What of a process in hand is in the history: the question** *(2026-12-24,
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
  **Fixed 2026-12-25:** **Decided: the list of effects stays the window's**,
  since it is a tool applied to one selection after another and in any file,
  where the curve is of one file's timeline; the manual now says that the two
  differ there, and the status line names what an undo took back. **A step over
  the gain curve shows it**, as the process in hand, its panel with it: the undo
  of an Apply, of a Reset or a Cancel, and of a point, which used to change what
  nobody saw; the Apply done again puts it away (`AudioEditor::curve_walked`).
- ✅ **Edit > Edit Channel does not say which channels are chosen** *(2026-12-25, by
  two explorers)*. Misleads, small: no entry is checked, with twelve channels the one
  chosen may be out of sight, and with the gain curve in hand the menu is the one way
  to choose, since the curve's scale stands where the rulers are, which the manual
  does not say. Fold Channel does not say which are folded either. A design error:
  `channel_entries` (`src/chrome.rs:1163`) makes its entries with no state. Missing
  test: with the second channel chosen its entry is checked and the first's is not.
  **Fixed 2026-12-25:** **Each entry that names a channel has a state**
  (`AudioEditor::channel_actions`): checked where it is chosen, folded or the
  one shown, and Edit All Channels where none is chosen. The manual says that
  the menu is the way while the curve's scale stands where the rulers are.
- ✅ **What an edit of some channels, a region and notes recorded do in the cases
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
  **Fixed 2026-12-25:** Decided one by one: - *a channel left out*: what a hand
  writes lands under it, so the pencil and a sample moved are refused there; a
  selection, a region's or the brush's, says when and at which frequencies, and
  the channels chosen say where, whichever row it is drawn on; - *Paste Mixed*
  leaves the cursor at the end of what it put in, as a paste, and makes the take
  longer where it runs past its end; - *a save in a depth of integers* says by
  how much the take passes full scale, read off the peaks the window draws and
  not counted, which would read the whole take again; - *a region with only the
  waveform shown* stays a selection of time: what is seen is what an edit acts
  on. The manual says it, and the 12 dB of Boost Region; - *notes recorded past
  the end of the box* stay in the sequence, the box as it was, and the status
  line says so: a box that grew would cover what is after it; - *a time with no
  band* is measured over every frequency, as it is edited; hearing it alone is
  still refused, with the reason, since a time is heard as it is; - *Hear Region
  Alone* stays on with nothing to act on, being the window's switch, and the
  manual says that the take is then heard whole; - *an undo of an edit of a
  region* keeps the region since a step of the history puts back the selection
  its edit was made over; - *the list of files* marks each one with unsaved work
  as the title marks the window. The manual says the four things of recording,
  of the tail of an echo and of a note inside another in a file of MIDI.

- ✅ **The multitrack's position cursor stays on its second when the tempo
  changes** *(2026-12-25, checking a ramp turned on by script)*.
  `docs/app-behavior.md` and the manual say that the cursor stays on its beat,
  and the roll's does (`Roll::cursor` is in beats, and `roll_update` stands the
  transport on it again). The multitrack editor keeps its cursor in seconds
  (`src/multitrack/editor.rs`), so with the cursor at bar 3 of 120 beats a
  minute, a ramp down to 60 written before it leaves it at `2:3.296`. The fix
  is the roll's: a cursor kept by its beat, with the transport stood there
  again by any step that changes the tempo map, an undo and a redo included.
  **Fixed (2026-12-26):** the multitrack's cursor is kept by its beat
  (`multitrack/editor/cursor.rs`), as the roll's is. Whatever changes the
  tempo map, an undo and a redo included, tells the window where the beat now
  falls and stands a stopped transport there; one that rolls or is paused
  stays where it is and goes back to the cursor's new place.

- ✅ **An undo pressed in a plugin's own editor is the plugin's**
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
  **Fixed (2026-12-26):** decided with the user, the keys are always the
  owner's. The entry held that no path reached a plugin whose window selects
  its keys; a passive grab on the parent does, since the X server looks at it
  first. The helper takes both keys, the server tells them in `/plugin_edit`
  as `undo` and `redo`, and the multitrack or the audio editor that sounds the
  effect steps its history. Tested with the keys pressed over a CLAP and a
  VST3 editor (`docs/decisions/plugins.md`, "A plugin's window gives its undo
  keys to whoever owns the edits").

- ✅ **A lane takes its notes whole** *(2026-12-20, closing the cost of an
  edit of one note)*. What plays a sequence is handed all of it on each edit
  (`/lane_set`): placed, written as JSON and read again. Of a note let go of
  in a roll of 5000, 15.7 ms, that is 8.6, and it is most of what still grows
  with the sequence; at 500 it is 0.9. **The question:** a command that amends
  a lane, its notes named by an id the lane does not have today, or the data
  handed typed where the engine is in the same process. Neither is felt until
  a sequence is thousands of notes long.
  **Fixed (2026-12-26):** decided with the user, a command that amends. A note
  of a lane has an id, and `/lane_amend` names the notes that changed and
  those removed; both playbacks compare what the lane holds with what it is to
  hold and send that. In release, giving a lane of 50, 500 and 5000 notes one
  that changed takes 0.014, 0.05 and 0.6 ms where the whole took 0.09, 0.57
  and 6.5. What is left of an edit's sound is placing the notes and rendering
  their keys, 5 ms at 5000.

- ✅ **An effect that is not heard stops every mixdown, and says the wrong
  reason** *(2026-12-27, exploring the plugins)*. With a plugin the server
  refuses or that faulted, a render ends in "a def it names is not known",
  names neither the plugin nor its track, and bypassing it does not help. The
  message names the effect and the track, and what a bypass leaves out is not
  asked of the render. Nor does the window say that a plugin faulted while it
  played. No test covers either.
  **Fixed (2026-12-27):** what does not fit is left out with its reason
  (`nodes::Unfit`), which the panel, and the render with the names of the
  effect and its track, say. A render does not ask for one that is bypassed.
  The engine tells the window that sounds a plugin when it stops and why.

- ✅ **A plugin's list is drawn as a switch** *(2026-12-27, exploring the
  plugins)*. "Sidechain type" and "Filter type" of a compressor show a switch
  over a value of 0.667. The cause was not looked for: either the parameter's
  steps are lost on the way from the format or the panel chooses by the range
  alone.
  **Fixed (2026-12-27):** the plugin declares whole steps over a range of 1
  and holds the list as a fraction, which read as a switch. Where it names
  something between the two ends, the steps are found by their names as it is
  scanned.

- ✅ **A curve over a switch or a list of an effect is a ramp** *(2026-12-27,
  exploring the plugins)*: it passes through values the parameter does not
  have, where it is drawn and where it is played. It goes in steps.
  **Fixed (2026-12-27):** the curve keeps the control's step beside its range,
  and the rule a mute's curve has (`target::Takes`) reads it: its segments
  hold, its points land on a value, and a trim over it is refused. A curve
  made before is as it was.

- ✅ **A stereo plugin on a mono track is offered and cannot sound**
  *(2026-12-27, exploring the plugins)*. Insert accepts it, and the line under
  it gives several guesses instead of the reason. **To decide**: whether the
  menu leaves it out, or the track is made stereo by it.
  **Fixed (2026-12-27):** decided for neither: it plays there, given the track
  on every channel and averaged back (`mixer::fitted_graph`;
  `docs/decisions/plugins.md`, "An effect wider than a mono bus is folded
  back onto it").

- ✅ **Long names are cut to where they say nothing** *(2026-12-27, exploring
  the plugins)*: the rows of curves all read "plugin sidechain compressor ...",
  and the controls of a page "Filter ...". The part they share is what is to
  be left out.
  **Fixed (2026-12-27):** a curve is named by its control first, with the
  effect after it, and a control's name has a line of the panel to itself.

- ✅ **The line about the microphone stays after it is given** *(2026-12-27,
  exploring the editor in a page)*: "the browser is asking for the microphone"
  stands on the status bar with the track armed and heard. What opens the
  input tells the engine and no window (`clausters-gui/src/host/web/apps_engine.rs`).
  **Fixed (2026-12-27):** the window told to wait for the input is told when it
  opens (`Editing::input_opened`), with the tracks it has nothing for.
- ✅ **Each turn of a loop warns while it records** *(2026-12-27, exploring the
  editor in a page)*: the lane sends the synth that writes the file again and
  the server refuses the id, which is how one file is opened once
  (`clausters-editing/src/recorder.rs`). It is right, and it is logged as a
  fault, twice a turn.
  **Fixed (2026-12-27):** the lane is emptied once its synths are made
  (`Recorder::started`), so a turn finds nothing to ask for.

- ✅ **Ripple does nothing to the boxes held** *(2026-12-27, used by hand)*. The
  policy acted on a time range swept on the ruler and on an insert paste; a
  delete or a cut of the boxes held left the gap whatever it said, so it read
  as broken. A design error: the boxes' verbs were written before the policy
  and were never told it, and a Delete was the picture's, which reported the
  boxes left.
  **Fixed (2026-12-27):** a delete is asked of the owner as a cut is, and both
  take the regions out with `area::remove`, which closes the time the lane no
  longer covers, per track or on all of them, and cuts or removes no region
  that was not held. A move and a trim do not ripple: the policy is of what
  deletes and what opens time.

- ✅ **The headers' new switches have not been looked at in a running window**
  *(2026-12-27)*: the `A` and `E` borders, a curve's `W`, the fainter wash of
  what a folder holds, in the dark and the light theme, and a curve written by
  a hand with it armed.
  **Done (2026-12-27):** looked at in a headless session, in both themes.

- ✅ **A recording lands as an empty box for some seconds** *(2026-12-27,
  exploring the editor in a page)*: 2 s for a take of 20 s, 5 s for one of a
  minute, measured in a browser that draws in software. The box is placed
  before its peaks are measured (`editing/multitrack_recording.rs`) and the
  host then sums the samples itself; whether it turns to the peaks once they
  are whole was not traced.
  **Fixed (2026-12-27):** a take is measured as it is recorded, by a thread
  that reads its file as it grows (`clausters_app_engine::following`), and its
  peaks are written before it lands, so nothing is left to measure and the box
  is drawn at once. Where no thread can be made (a page that is not isolated)
  it is measured after it lands, as an imported file is.

- ✅ **What an undo selects outlives the next undo** *(2026-12-27, exploring files
  of other formats)*. In the audio editor an undone cut selects what comes back,
  as `docs/app-behavior.md` says; a second undo leaves that span selected, over an
  edit it has nothing to do with. To settle: a selection the last step made gives
  way to the next step's (`step_landing`, `src/audio/editor.rs`), where one the
  hand made stays.
  **Fixed (2026-12-27):** a design error, the rule having spoken of the cursor
  and never of who made the selection. The view keeps which selection a step
  made; the next step replaces it or lets it go, and an edit made over it keeps
  it as the hand's.

- ✅ **What a score read from another format loses is not said** *(2026-12-27,
  exploring the scores)*. The engraver converts an ABC, a Plaine & Easie or a
  MusicXML to MEI, and its reader leaves things out: an ABC's first and second
  endings are gone, and the value its tempo counts, so `Q:3/8=110` plays at 110
  quarters. The window opens the page as if it were whole. The engraver logs
  part of it, and `clausters_verovio::complaints` returns that log with no
  caller: the import takes it, compares what it can count (the endings, the
  tempo) and says the rest on the status line.
  **Fixed (2026-12-27):** a design error: the engraver's port had no way to
  answer its log, and nothing held the text against what was read of it.
  `clausters_notation::unread` does, for the endings, the tempo and the tunes of
  an ABC and the endings of a MusicXML. The tempo is given back to the model, so
  `Q:3/8=110` plays at a dotted quarter, and what is still missing is said on the
  status line of the page, the roll or the multitrack that opens the file.

- ✅ **A system break after an ending is not drawn** *(2026-12-27, exploring the
  scores)*. The break is in the model and in the MEI, and the engraver ignores
  one that follows an `<ending>` when it lays the systems out by itself
  (`CastOffSystemsFunctor::VisitSb`). With `encoded` breaks it is read, which
  would have the crate write every break of the page.
  *Fixed 2026-12-27.* A programming error in two places. The breaks a score
  carries were handed to the engraver as hints, which it follows only after a
  measure: where one follows an ending the page is now laid out twice, first
  with the break written as the ending's last thing and the engraver's own
  breaks read back, and then as those say (`Grid::breaks_after_ending`), which
  is how a page break already went. And once the endings stood on their own
  system the measure of the staves counted an ending's bracket as one, since it
  went by the length of a stroke: a staff line is now what the engraver says is
  one, as the host already read it, in the one function the systems, the step
  and the staves are all measured by (`svg::staff_lines`). Held by
  `a_system_break_after_an_ending_stands`.

- ✅ **A press that lets the selection go takes the drag after it** *(2026-12-27,
  exploring the scores)*. On blank paper the first drag with something selected
  only deselects, and the second scrolls the page: the element's claim cannot
  report and decline the gesture at once. It is settled with "A sweep over blank
  paper selects what it covers", under "What a score editor's hand expects and
  this one has not" in "Future directions".
  *Fixed 2026-12-27.* A design error in the vocabulary of a press: an element
  took one or declined it, and a page that lets its selection go does
  something and holds nothing. A claim has a third answer, `Claim::Pass`, what
  the press did and the press handed back, so the drag that follows is the
  plane's and the pointer over the paper is its open hand. A sweep that selects
  is a tool of its own and stays where it was, in "Future directions".

- ✅ **Syllables are spaced for a face they are not drawn in** *(2026-12-27,
  exploring the scores)*. The engraver lays the lyrics out with the widths of its
  own serif face and the host draws them in Inter, so long syllables touch and a
  dash falls under a letter.
  *Fixed 2026-12-27.* A design error: the text of a page was drawn with its
  capitals at the height a serif's have, and the host's face has larger small
  letters for its capitals, so it came a tenth wider than the room it was
  given. It is drawn with its small letters at the serif's height
  (`CAP_PER_EM`), which makes it as wide as the page was laid out for, and the
  engraver is still followed and not adapted. Held by
  `a_syllable_is_as_wide_as_the_room_it_was_given`.

- ✅ **A box of notes made from nothing** *(2026-12-24, exploring the history as
  a list)*. A hand has no way to begin a part in the multitrack: a box of notes
  comes only from File > Import > MIDI File..., and a script places a sequence of
  its own. To settle: the verb and where it is (a track's menu, a time range), and
  how long the box is. `X9.1`, the clone, makes one from another and not from
  nothing.

  *Found 2026-12-25, exploring the notes recorded:* a track of notes to record into has
  no verb either. A new track records the sound card until an instrument is put on it
  from the effects' panel, and neither a menu nor the manual's "Recording" says so.

  *Done 2026-12-27.* Two verbs of the Track menu and of both clients. **Add box of
  notes** (`add_notes`) places an empty sequence on the track held, or on a new
  one: over the time range, or a bar long from the position cursor, which is what
  a hand sees of the grid. It goes by the import's road (`import::notes`), so it is
  one entry of the history and a save writes its file, and it counts from the bar
  it starts in by the multitrack's tempo and meter, as a recording does. **Add
  track of notes** (`add_notes_track`), in the menu bar and in a track's own menu,
  makes a track with the server's own instrument, which is what makes a track
  record notes, and leaves it held. A box the window made opens its roll for a
  script too: the client read its own copy of the file's sources and refused it.

- ✅ **A gain that raises, among the audio editor's processes** *(2026-12-24,
  exploring the audio editor's processes)*. The gain curve goes from 0 to 1, by
  decision ("it attenuates and never boosts", `src/audio/editor/envelope.rs`), so a
  phrase recorded too quiet can only be met by lowering the others, and the Process
  menu has no gain and no normalize; the multitrack's Normalize is of a box. To
  settle: a gain and a normalize over the selection, or the curve's range up to the
  +6 dB of the mixer's levels. The manual says nothing of the range today.

  *Done 2026-12-27.* The curve keeps its range, which the manual now says, and the
  Process menu and both clients have two verbs over the selection, each asking its
  decibels in a form: `gain(db)` and `normalize(target)`. A normalize measures the
  span exactly, not from its peaks, whose blocks reach past the selection's ends, and
  the gain goes on from the measure; that road is the one a cut takes after its copy,
  made general (`Continued`). A form is answered before the work it asked for begins,
  so it goes down at once.

- ✅ **The punch and what is recorded, in sight** *(2026-12-24, exploring the
  recording)*. Once the selection it was made from is gone, nothing on the ruler
  says where the punch is, in a file opened again either: only its switch is lit,
  and "the punch is behind where the recording starts" cannot be understood. A
  hidden track that is armed records and only the list of the tracks says so. To
  settle: a span on the ruler, as the loop's, whether a hand moves its ends, and
  what the status line says as a recording begins and ends, which is "Record" for
  both.
  **Done 2026-12-27.** The time ruler takes a `punch`, drawn on the row of its
  ticks in the ink of what is recorded, whatever is selected and in a file opened
  again; a hand moves either end, one entry each, and an end that was not moved
  stays exactly where it was. It is no span of the sections' lane, where it would
  lie over them. A recording says `recording on <tracks>` as it begins and
  `recorded on <tracks>` once it lands, the tracks out of sight marked, and one
  all outside the punch says that; a roll says how many notes it recorded. What
  is refused past the punch says what to do. "The input is open" was said as a
  refusal and is news. A change of the punch reaches the ruler alone.

- ✅ **A file is edited in one format and written back by rules: the sequence is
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

  *Done 2026-12-27.* The notation mode is the window's, over every sequence but
  one written for MIDI: the roll shows the page the sequence reads as and writes
  back what an edit changed there, and turning it on asks once, in a form, for
  what the page needs and the sequence does not say. A sequence has a file of its
  own, `.clseq`, a page included, so a score opened in a roll is saved as one
  under a name asked for. Save as writes any kind, and another than the window's
  own is a copy, with what it leaves out said first. A MIDI file's meters and key
  signature are read and written, and a score read into a sequence and written
  again is the score it was, its silences with it. The decisions are "A roll shows
  a sequence as its page, and its mode is the window's" and "A sequence is the
  pivot between the kinds of file it is written as" (`docs/decisions/notation.md`).

- ✅ **A ramp drawn across a curve's lane in the roll** *(2026-12-27, exploring
  the notes of MPE)*. A drag across the velocities draws a ramp and, with the
  pencil, a freehand stroke; over a controller's or a bend's lane the same drag
  goes to the sweep, and a curve is made point by point with `Ctrl`. The
  velocities' gesture is the one to extend (`press_velocity`, `drag_ramp` in the
  host's `elements/notes/curves.rs`).

  *Done 2026-12-27.* A drag across a curve's lane, off its line and its points,
  draws a ramp over the span it crosses, and with the pencil a freehand stroke in
  as few points as pass it within a pixel; both are the shared curve's
  (`elements/curve/stroke.rs`), and the lane says where a press means them. On its
  line a drag bends the curve, as before. The span is written over by the
  document's own `splice_points`, whose cut lost the value a curve stepped from
  where the cut fell on the step: a second stroke from the same place moved the
  curve before it. The cut keeps both values now.

- ✅ **The chain of sections played live** *(left out of `X66`,
  2026-12-09)*. A chain is heard by flattening it into the timeline, one
  edit. Playing the timeline in the chain's order without writing it needs
  the transport to jump between sections, which the playback's lanes do not
  do.
  *Done 2026-12-27.* A transport plays a list of spans of its axis in their
  order (`/transport_chain`, `engine::Chain`): the jump out of the span in
  hand stands where a loop's wrap does, so the readers, the event lanes and
  the playhead follow it as they follow a loop, and the position is the
  timeline's throughout. The multitrack plays its chain with a switch of the
  window's (`play_chain`: Track > Sections, the Arrange panel, a member of
  both clients), over the cursor's section or from the chain's start.
  Found on the way: a jump that lands where the reading before it was
  spliced faded in from silence, since the kept frames were not taken as over.

- ✅ **A parameter's first pass written by a hand is late by what the effects
  before it take.** *(Found 2026-12-28, exploring effects that are late.)* A
  curve is read as late as the audio of the node it moves, so writing over one
  keeps its place. A parameter with no curve yet is set at once, on audio that
  is already late by the effects before it: what the hand did against what it
  heard is written at the transport's position, that much after the audio it was
  meant for. It shows only where an effect of tens of milliseconds comes before
  the one being written. The place of a written point is the one to correct, by
  the latency before the node, as a recording's is.

  *Closed 2026-12-28: it does not occur, and what was there was another fault.*
  A hand on a control no curve moves edits its value, in any mode, and writes
  no pass. A curve armed with no points is first given the line it rests at, so
  the hand always writes over a curve, and holds its value on the curve's bus,
  which every reader takes as late as the audio it moves. A pass written after
  a late effect is heard again where the hand was
  (`a_pass_written_after_a_late_effect_is_heard_where_the_hand_was`,
  `a_control_with_no_curve_is_edited_while_a_mode_writes`). The test found that
  a script's play, pause and stop left a latched pass open and unwritten, which
  only the window's transport ended: one function ends it for both now.

- ✅ **A pass of a loop of notes opens every pass** *(found 2026-12-28, by an
  exploration with a MIDI keyboard; a decision)*. A recording of notes under a
  loop is one file with the passes one after the other, a box to each, as a
  recording of sound is. The roll of any of the boxes shows the whole
  sequence, with nothing that says which stretch the box plays, and Quantize
  and Delete with nothing selected act on the passes that no box in hand
  plays. Two ways: **(a)** the roll opened from a box knows it: it opens at
  the box's part, marks its ends, and a verb with nothing selected keeps to
  what lies between them, which would also serve a box split from another; or
  **(b)** each pass is recorded as a sequence of its own, which leaves the
  boxes of a split as they are. (a) is the wider answer and keeps the file as
  it was played.

  *Closed 2026-12-29 with (a).* It was a design error: the double click gave
  the roll the source and not the box, so nothing in the roll could tell the
  part from the rest. The region travels with the source now, the multitrack
  says what it plays, and the roll edits that part ([the
  decision](../../decisions/apps.md#a-roll-opened-from-a-box-keeps-to-the-part-the-box-plays-2026-12-29)).

- ✅ **An edit asked just after a file or a recording lands is refused now and
  then** *(found 2026-12-30, in the page suite)*. The multitrack's acceptance
  page (`clients/web/tests/multitrack-editor.html`) failed once in some fifteen
  runs with "the object has pending work" and has not failed again, on an idle
  machine or a busy one. The page asks for an undo or a save as soon as the
  box is in the document, while the operation that placed it may not have
  ended (`application::operations`). To settle: whether a script's verb waits
  for that end instead of being refused, or the box is told once it has.

  *Fixed 2027-01-01.* It was the save and never the undo: the peaks of a file
  that arrived are measured over a snapshot, which an edit may be made beside,
  and a save is refused beside anything under way. One asked as an import
  landed was refused each time, and only how soon the page asked made it
  rare. A design error: a save already waited for a recording that was
  landing, and for no other work. It now waits for whatever is under way on
  the multitrack, and says so.

- ✅ **The first and the last effect of a box left a hole of 8 to 22 ms, and
  so did a pan that widens a track** *(2027-01-01, a review of the
  applications' graphs)*. A design error: the box was given a reader over a
  ring that began empty, and the ring was filled once the reader asked. A take
  that other nodes come to play is read ahead from where the transport is, and
  the commands that put those nodes there wait until it has been, so both land
  on one sample. Taking an effect out was an instant cut; it fades out, and is
  freed on a later turn of the application, where a region with no other goes
  back into its track's take.

- ✅ **A send taken before the effects changes when its track is frozen**
  *(2027-01-01, a review of the applications' graphs)*. The render is taken
  after the effects, and the send then reads it.

  *Settled 2027-01-01.* Neither: what a freeze does was not written. The field
  has the render stand for the contents and the effects together, with the
  sends left to the hand, and that is what it does here. A second render for
  one send would play two takes of a track to keep one tap. It is a rule of
  `docs/app-behavior.md` now.

- ✅ **A mono input on an empty panned track is heard up to 3 dB under the take
  it records** *(2027-01-01, a review of the applications' graphs)*.

  *Fixed 2027-01-01.* A design error: a track is as wide as what it holds, and
  one that holds nothing took the width of its document, two, so one input was
  spread over two channels and then balanced, while its take made the track one
  channel wide and was panned. A track that holds nothing is now planned as
  wide as the input it is armed or monitored with.

- ✅ **Names missing or hard to read in the node tree** *(2027-01-01, a review
  of the applications' graphs)*. The group of each channel of a mono effect
  and of each note under a channel's curve have none, `sum:12`, `fx:1` and
  `clip:9` name an id alone, and the group of curves is made with no curves in
  it.

  *Fixed 2027-01-01.* A programming error. The server names the groups a graph
  makes, a nested graph by its def and what a slot is given by the slot, and
  the applications name an effect by its def, a box and a bus by what the
  document calls them, each with its id. The group of curves is made with the
  first of them.

- ✅ **A track made wider or narrower as it plays cuts its effects' tails**
  *(2027-01-01, a review of the applications' graphs)*. A mono track given a
  stereo box or a panned one is another graph, made in place of the one there
  was: what it plays goes on with nothing missing, and a reverb of its chain
  begins again. The old one would have to be kept with nothing read into it
  until it is silent.

  *Fixed 2027-01-01.* A design error, as it was put: a graph was made in place
  of another and what the other still had to sound went with it. The one there
  was is kept under names of its own with what plays into it freed, the boxes
  with effects among it, and the application frees it once its meter has
  fallen.

- ✅ **The host's memory grows over many cycles of opening and closing**
  *(2027-01-01, a review of the applications' graphs)*. 152 to 211 MB
  resident, slowing; not explained.

  *Fixed 2027-01-01.* Three programming errors, each something a closed window
  left. The host kept the name of every widget of it, in a table of a finite
  space that would in the end have refused to open another; the context kept
  the closed multitrack with its editor; and a table of ids took the whole of
  its space at once, a megabyte for the few each editor names. A window opened
  and closed with nothing in it kept 418 KB and keeps 82, with a file 362 and
  26, and the whole cycle stands at 73 MB where it went on past 93.

- ✅ **What a session costs with nothing to hear** *(2027-01-01, a review of
  the applications' graphs)*. With 44 tracks and 83 effects a block took 532
  us of 1333: a fully wet effect still copies and blends the dry sound (about
  17 %), the meters and the loudness run with nobody looking (about 10 %), a
  silent track costs what a sounding one does (4 to 7 us), and the ways out
  run while stopped (36 to 53 us). Each is a design to decide.

  *Settled 2027-01-01*, measured over 40 stereo tracks and 80 effects in
  blocks of 1333 us, each node against one that did not change, since the
  processor's clock moves a time in microseconds by two. Playing, the nodes
  went from 360 us a block to 288 at one clock, and what was left of each
  part was decided:

  - A wet effect's copy and blend cost a sixth less, and stay: they are what a
    bypass fades to without a hole.
  - The meters cost what they did. A track's header shows its own, so a window
    on a screen always looks at them.
  - A silent track goes on costing what a sounding one does. Whether an effect
    or an instrument is done cannot be known from outside it, and a session
    has to fit at its fullest, which skipping the silent ones does not help.
  - The ways out while stopped are some 24 us, under two hundredths of a
    block: an input is heard through them with the transport stopped.

- ✅ **The first effect of a box came in at once as it played** *(2027-01-01,
  a review of the applications' graphs)*. A design error: a box with effects
  is read apart from its track's take, so the graph that plays it is new, and
  one made new has its effects whole from its first sample. The box had been
  heard without them, in the take, and a filter began from nothing with a
  click. They fade in now, as the later ones of a chain did, and stay whole
  where the box is made again with its track.

- ✅ **Two hosts that write audio into one folder may choose one name**
  *(found 2027-01-01, reading why a walk of edits heard another's take)*. A
  freeze, an import or a recording takes the first name no file has
  (`import::unique`), and the file is there only once it is written, so
  another process with a project in the same folder may choose it meanwhile.
  Within a host the names chosen are kept and do not meet. **The fix's
  shape**: the file is made, empty, as its name is chosen, by a create that
  fails where one exists; what writes it goes over that one, and a write that
  fails or is called off removes what it made. To settle with it: the callers
  that ask for a name to show it and write nothing.
  *Done 2027-01-01.* The name is taken as it is chosen, as an empty file made
  only where none is (`platform::files::claim`), and given back by what is
  refused, fails or is called off. A recording is named by its track and by
  when it was made, too. What a save names is an entry of its own.
