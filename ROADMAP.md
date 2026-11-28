# Roadmap — what is open, sorted by what kind of work it is

*Rewritten 2026-08-26. The previous sequence was two numbered phases and a list
of what they deliberately left out; what it stopped describing is the tree as it
stands, where almost nothing pending is a phase and most of it is either a small
gap found by use or a milestone left hanging at the edge of a closed track. So
the order is no longer by date but **by kind**: what is a fix, what is a review
somebody has to sit through, what is an unfinished milestone, and what is a
track nobody has opened. A rewrite **drops what is done** and reorganizes what
is left: this file is not a record of anything, and the record of what shipped
is the git history and each plan's own checkbox.*

**This file is temporary, and it defines nothing.** It is a working index over
pending work that lives, already written, across several `PLAN.md` files —
milestones with their own labels, and entries in a plan's "Found by use",
"Future directions" or "Open decisions" lists. A line here says only *what kind
of thing* an entry is and *what it is related to*; the content, the decisions
and the acceptance are read in the plan that owns it, and if the two disagree
the plan wins and this file is stale, which is the normal way for it to be
wrong. When what it holds is exhausted the file goes away; nothing is ever
written here first.

**The destination this order serves**, restated 2026-09-06 when the arrangement
stopped being a projection: **the three classic applications over one document**
— an **audio editor**, a **multitrack editor** and a **score editor**, each
built on the session in `crates/clausters-document` (source, region, lane,
track, automation), each programmable from the GUI host and driven identically
from every client, on a model **usable and correct at real sizes** rather than
at an example's.

**What that replaced**, so the change is not silently absorbed: the destination
used to be "a composition built in Python, drawn as a multitrack editor". The
model under it was `clausters.form`, a client-side tree with the multitrack
*projected* out of it, and a projection has nowhere to keep the state a
multitrack actually has — which track a thing is on, its order, its placement,
its identity. That state ended up in the widget tree, which is drawn, and
drawing frees. `FormEditor` was removed on 2026-09-06 with its examples, its
tests and the book chapter built on it; `clausters.form` is retained frozen as a
small set of data structures with no view. The design that replaces it is
`crates/clausters-document/PLAN.md`, "The turn: the arrangement stops being a
projection" (`O21`-`O24`).

**Taken first, and everything below is read against it**: `O21`-`O23` closed
2026-09-06 and 2026-09-07, and of **`O24` — the three applications** the
**multitrack editor** is done: `O25`-`O33` put its projections, its
conversation, its playback and the application itself in the shared crates, run
by the standalone host and bound by both clients, and a saved session opens and
sounds from all three. **The application-scope track is closed**
(`crates/clausters-gui/PLAN.md`, AP track): the samples editor is the second application
in `crates/clausters-apps`, and the undo order over both is the crate's editing
context, in both clients and the standalone host. The applications after the
multitrack — a buffer editor, the notes editor, the score
editor, and which composed views get one — are milestones of
`crates/clausters-apps/PLAN.md` (`X2`-`X6`, `X11`), each opened on a question rather
than on a design; the notes editor is done but for its recording, and the
score editor is done, and its options whose behavior is not defined yet
continue in `X11`.

Where the work lives:

| Track | File | What it is |
|---|---|---|
| `Ox` | `crates/clausters-document/PLAN.md` | the document: tree, intents, log, session, bindings |
| `Xx` | `crates/clausters-apps/PLAN.md` | the applications over the document, each written once |
| `Dx`, `Hx`, `Ax`, `Kx`, `Ex`, `Gx`, `Lx`, `Px`, `Nx`, `Vx` | `crates/clausters-gui/PLAN.md` | the GUI host: gestures, undo from the hand, measured layers, the widget API, the patcher, the score model, the host seen and driven by a script |
| `Cx` | `clients/python/PLAN.md` | the Python client |
| `Wx` | `clients/web/PLAN.md` | the web client |
| `Mx`, `Sx`, `Tx`, `Rx`, `Bx`, `Ux`, `Jx` | `crates/clausters-server/PLAN.md` | the server, its engine in the browser (`Bx`), and third-party plugins (`Jx`) |
| `APx` | `crates/clausters-gui/PLAN.md` (AP track) | the application scope: the window set, the derived widget id, the reconcile, one undo order |
| `Qx` | `crates/clausters-notate/PLAN.md` | from a performance to a page: beats, quantization, meter, voices, spelling |

Entries that carry no label are **plan entries, not milestones** — they are named
by their own title and by the plan that holds them. **A pointer names the plan
and the section, and quotes the entry's title verbatim**, so it is found by
searching for the title rather than by reading the plan through. If a search
comes up empty, this file is stale and the plan is right — that is the normal
failure, not a sign the work vanished.

**What gets written down, here or in a plan: what is still open, and nothing
else.** A bug found and fixed in the same pass is **not** an entry — its story
(what was wrong, why, how it was fixed) belongs in the **commit message**, which
is the record of what shipped. What may survive it is the *general* thing it
exposed: a class of problem nothing covers, a rule nobody stated, a decision
nobody took. That is written down, as an open item, and the bug is not. Closing
a checkbox that was **already** open is the other case and stays right: that
entry was pending, and it keeps the record of what was wrong.

Section 0 is the one sequence taken first. The three sections after it,
and the line between them:

1. **Fixes** — something is wrong, missing or duplicated, and what to do about
   it is already known. No decision stands in front of the work.
2. **Tests and reviews pending** — work that is not a change to the tree at all:
   somebody has to run something and watch it. It is separate because it is the
   one kind of work nothing in CI does and nothing in a plan's checkbox implies.
3. **Milestones left hanging** — numbered milestones in a plan whose track is
   otherwise closed, split by whether a decision comes first.

## 0. Before anything else: one implementation of each thing

*Decided 2026-11-27 with the user: this sequence, whole, is taken before
any other entry of this file.* The audit (`crates/clausters-gui/PLAN.md`,
`G51`) found the same thing written twice across the host, the shared
crates, the server, the clients and the tools, and the milestones that
remove it are spread over several plans; this is their one order. Each
keeps what a hand, a client or a file sees as it was, but for a bug fix
or a design error named as one. The rules and their checks come first, so
the rest is done under them; then the notes and the tools; then the cases,
from the lowest layer up; the two windowed fronts, the largest, last.

**Taken in stages, one at a time.** The nineteen milestones are grouped
below into stages, each one a piece of work that fits a working session:
a large milestone is a stage of its own, or two, and small ones that touch
the same layer share one. **How a stage is worked:**

1. **Start** by reading the stage's entries in their plans and checking
   that each case still stands as written (the tree moves; a case already
   gone is said so in the record, not redone).
2. **Do** the work under `G53`'s rules once they exist: callers moved and
   copies deleted in the same commit, the existing suites passing with no
   test edited, a bench before and after where the audio thread or the
   command path is touched, a bug fix or a design error in a commit of
   its own and named as one.
3. **Close** each milestone the stage finishes as every milestone closes:
   its checkbox ticked with the record in its plan, the docs it touches,
   fmt, clippy, the checks and the suites the change reaches, committed.
4. **Drop the stage from this list** in the closing commit, so what is
   left here is only what is open, and say in the next stage's lines
   anything the work found that changes it.
5. **Summarize, then compact.** The stage ends with a summary in the
   conversation of what is left: the next stage, its milestones, and any
   decision or case the work turned up. Then the conversation is
   compacted (`/compact`, the user's), and the next stage starts from
   this list and that summary, never from memory of the last one.

**The stages:**

1. **The rules, written.** `G53`, first half: the section "One
   implementation of each thing" in `docs/architecture.md`, the table of
   each concept's owner, `AGENTS.md`'s paragraph, and the checks over the
   crate graph, a plan deferring a replacement's callers, an item left
   open in the archive and a tool script nothing names
   *(`crates/clausters-gui/PLAN.md`, "G51, G53–G62")*.
2. **The rules, checked.** `G53`, second half: the checks of a function
   named alike in two crates and of lines shared by two files, each with
   the list of today's cases that only shrinks; `G53` closes *(same)*.
3. **The notes.** `G54`, skills and development notes with one home for
   each rule *(same)*.
4. **The tools.** `G55`, one entry for each check *(same)*, with "The
   benchmark's JSON is read twice" *(`audit/PLAN.md`, Found by use)*.
5. **The shared leaves.** `G56`, the platform's folders, the stores and a
   prop, each read once *(`crates/clausters-gui/PLAN.md`)*.
6. **Sound files.** `R13`, a sound file is read one way
   *(`crates/clausters-server/PLAN.md`, R track)*.
7. **The server's small kernels.** `R14`, a MIDI message parsed once, and
   `R16`, the DSP's kernels once *(same)*.
8. **OSC.** `R15`, one OSC codec and one OSC score file *(same)*.
9. **The command line.** `R17`, parsed once *(same)*.
10. **What the core answers the clients.** `C75`, the server's replies
    parsed once, and `C78`, a bundle written once
    *(`clients/python/PLAN.md`, "C75–C78", landing in both clients)*.
11. **The clients' transport.** `C76`, the transport's arithmetic once
    *(same)*.
12. **The document's format.** `C77`, the document's types read and
    written once *(same)*.
13. **What was used recently.** `G57`, one list kept across runs
    *(`crates/clausters-gui/PLAN.md`)*.
14. **The smaller rules.** `G58`, the smaller rules written twice
    *(same)*.
15. **The host's layers.** `G59`, the host's layers with no exception
    *(same)*, with "A roll reads its marks' symbols from the score's
    palettes" *(`crates/clausters-apps/PLAN.md`, Found by use)*; split by
    family of exceptions if one session does not hold it.
16. **Scrolling.** `G61`, one model *(`crates/clausters-gui/PLAN.md`)*.
17. **The two fronts, designed.** `G60`, first half: what is the
    platform's behind a trait, the one front over it, and the first
    twins moved (the effects' dispatch, the input) *(same)*.
18. **The two fronts, joined.** `G60`, second half: the dock, the server
    leg and a window's state moved, every twin deleted; `G60` closes
    *(same)*.
19. **The closing sweep.** `G62` *(same)*.

## 1. Fixes

Each is small, owned by its plan, and blocked by nothing.

A fix that lands leaves no line here, because its plan's checkbox and the commit
already carry it.

- ⬜ **The `worklet` smoke timed out once in CI** *(`clients/web/PLAN.md`,
  Found by use)*. Intermittent, passes locally and on a rerun. The case now
  reports the step it stopped at and the page's console; what is open is the
  diagnosis, from the next timeout's output.

- ⬜ **A new session's first Save or track failed once in the eye pass**
  *(`crates/clausters-apps/PLAN.md`, Found by use)*. Seen once, after saving the
  session before it; not reproduced.

- ⬜ **A wrap on a block's edge can play a block of silence nobody counts**
  *(`crates/clausters-apps/PLAN.md`, Found by use)*. Seen once under full
  load closing the playback tests' entry; rare.

- ⬜ **After Save as and undo back to the original, the page's spectrogram
  keeps an edited picture** *(`crates/clausters-gui/PLAN.md`, Found by use)*. Not
  reproduced in five sequences on a GPU; waits for the exact steps.

- ⬜ **A playback test of the application's engine hung in CI**
  *(`crates/clausters-apps/PLAN.md`, Found by use)*. Once, 70 minutes; the
  wait it hung in is bounded now, and the next failure says where.

- ⬜ **A date in a file dialog is in UTC on Windows**
  *(`crates/clausters-gui/PLAN.md`, Found by use)*. The local offset is
  wired on a Unix and in a page; Windows needs its own call, checked on a
  Windows build.

## 2. Tests and reviews pending

Nothing here is a change to the tree. Each is somebody running something and
watching it, which is the one kind of verification this project has no automation
for — CI runs no example, and a plan's checkbox says a thing shipped, never that
a person saw it work.

- ⬜ **Nobody has watched the release gate stop anything** *(`crates/clausters-server/PLAN.md`,
  `R12`, the `⚠` clause)*. `R12` shipped: `verify` runs the full feature matrix
  and the tests, `build` and both `publish-*` jobs `needs:` it, and a
  `workflow_dispatch` rehearsal has been watched go green with the publish jobs
  skipped. What is unverified is the behaviour that is the gate's whole purpose —
  that a *failing* `verify` stops the run — and the obvious test is unsafe,
  because if the gate is misconfigured the run continues into PyPI and npm, which
  cannot be taken back. The plan carries the safe procedure (a fork or scratch
  repository, a deliberately broken tree, a `v*` tag) and says what does not
  count as proof. **Related:** it is filed here rather than in section 3 because
  the milestone's *code* is done; what is left is somebody watching it fail.


- ⬜ **Nobody has listened to `basics/patterns`**
  *(`docs/history/plans/python.md`, `C74`)*. The patterns arc closed with one example in two languages as its
  manual check; the Python render was run and the page's patterns, ties and
  slurs match the script's, but what it claims is audible -- the voice gliding
  where its notes are joined and re-attacking where they are not, the
  counter-line beside it -- has not been heard in either. **Related:** "An
  edit to a voice's legato or slur does not rewrite the other" is the arc's
  one open entry, in the same plan's Found by use.

- ⬜ **Nobody has listened to `basics/sc_vocabulary`**
  *(`docs/history/plans/python.md`, `C69`)*. The numeric builtins arc closed with one example in two languages as
  its manual check; the Python render was run and the web calls draw the same
  phrase, but what each claims is audible -- the squared-off signed `pow`, the
  folds coming and going, the Hann pulses, the breath -- has not been heard in
  either. **Related:** the arc's measurements are in the plan.

- ⬜ **Nobody has looked at `views/segments`**
  *(`docs/history/plans/gui.md`, `G45`)*. The host draws a list of segments over files; the pair renders a
  swelling tone with its peaks and draws it whole and with its halves swapped.
  To look at, natively and in a page: the drop at the seam, the fades meeting
  when zoomed into it, and single samples read under a deep zoom.

- ⬜ **Nobody has looked at `custom_element`** *(`crates/clausters-gui/PLAN.md`,
  `K16c`)*. It compiles against the public surface and opens; what it draws
  and what a press does are still to be looked at by eye.

## 3. Milestones left hanging

Numbered milestones whose track is otherwise closed. Each is owned and written in
its plan; the plan is where its acceptance is read.

### Waiting on a decision

- ⬜ **`S24` — a buffer's summary is read like its samples** *(`crates/clausters-server/PLAN.md`, S track)*. A stateless `/buffer_summary` read beside
  `/buffer_getRange`, for a host that cannot map the engine's memory (a page,
  a remote server) to draw a server buffer standing still without reading
  every sample back. **The decision:** whether it is worth a command, and
  whether `plot` is one of its users, and which example shows it.

- ⬜ **The audio editor's Edit menu names one entry per kind of edit**
  *(`crates/clausters-apps/PLAN.md`, Future directions)*. Apply gain envelope
  does not scale to a second process, and several effects per file need
  identity; a design first.

- ⬜ **The `N` track's other open one — a foreign score's layout**, `N7`
  *(`crates/clausters-gui/PLAN.md`, "N track — notation: the score model, and what
  is written on it")*. A **decision** before it is work: what opening
  somebody else's score should preserve, since the reader stores an
  engraver's beams and page breaks as though a writer had chosen them; no
  longer invisible, since the score editor opens a foreign file, lays it
  out in runs at its page breaks and changes its rhythms.

- ⬜ **The applications after the multitrack, `X2`-`X6`, the score editor
  continued, `X11`, and the multitrack continued, `X9`**
  *(`crates/clausters-apps/PLAN.md`, "The milestones")*. Each is written with
  what exists under it and what is open, and each opens on a decision:
  **`X2`** a buffer editor that draws a table by
  hand, where the wavetable conversion and what the hand edits are open, and
  which takes the generation `/gui_ack` carries and nothing reads; **`X3`**
  the notes editor, done but for its recording (`X3.10`), which waits for
  `T10` and is skipped for now; **`X11`** the score
  editor's options whose behavior is not defined yet, each defined before it
  is fixed (the first known: the arpeggio tool draws nothing); **`X6`** which composed views (scope, plot, waveform,
  spectrogram) get an application, and with it whether the heavy families
  become features a build can drop; and **`X9`**, the multitrack editor
  continued, whose first part is the clone (`X9.1`: a new sequence made from a
  clip or a stretch of one), postponed by the user until the multitrack's
  development resumes and waiting on `O21`(a). **Related:** an application
  inside another, under "The larger questions" below.

- ⬜ **`T3` — classification is once, at drain** *(`crates/clausters-server/PLAN.md`, T track)*. A
  bundle scheduled before `/transport_group` binds stays on the device queue even
  if its target becomes governed. It is documented behaviour today.
  **The decision:** whether to accept it as the contract or pay for re-classifying,
  which means rewriting a queue on the audio thread — an RT-safety cost against a
  case nothing currently hits.

- ⬜ **`K16` — the host's own documentation**, and its parts `K16a`/`K16b`/`K16c`
  *(`crates/clausters-gui/PLAN.md`, K track, Part C)*. With Part A done, the extension
  recipe is a public API and has no book to live in: the wire is a page of the
  server's book, driving a host is a chapter of the Python book, the component is
  a chapter of the web book, and how the host is built is a development doc. A
  reader who wants to *write an element* has nowhere to start.
  **The decision is `K16a` and the rest follows from it:** whether the GUI host
  earns a **fourth mdBook**, which the project's three-books-one-per-platform rule
  does not currently allow — is the host a platform; what moves and what must not;
  what a fourth `book.toml`, ReadTheDocs project and generated reference cost; and
  what it is called, since it would be the first book named by role rather than by
  platform. `K16b` (the widget author's guide) and `K16c` (`examples/
  custom_element.rs`, the smallest proof a third party can do it) are clear
  whichever way it goes; only their home is not.

- ⬜ **`C18` — cross-platform precise MIDI timing via in-band MIDI 2.0**
  *(`docs/history/plans/python.md`, "Future milestones")*. **The decision is already taken, with the user,
  and it is to defer:** live OS MIDI output stays best-effort, and the
  UMP-over-our-own-transport direction has no date. It is listed so that
  "unscheduled" reads as a decision rather than an oversight.



- ⬜ **A def a client sent does not sound in an application's engine**
  *(`crates/clausters-apps/PLAN.md`, Found by use)*: found moving the roll to
  the host. **The decision**, the user's: how data passes between clients and
  applications -- the client's defs sent to the engine, or named in the
  document.

- ⬜ **A MIDI file and an OSC score are sources, as a sound file is, and a
  session holds neither inside** *(`crates/clausters-document/PLAN.md`, Found
  by use)*, **with `T10` — the server records MIDI** *(`crates/clausters-server/PLAN.md`, T
  track)*, which writes the file this one points at. **The design:** how the
  document keeps ids and the edit log over a file that carries none, what
  `to_midi`/`from_midi` become, how a session written with `Location::Events`
  opens; and for `T10` its commands and the tempo of the file's ticks. The
  notes editor's recording (`X3.10`) waits on both and is skipped for now.

### The near work

- ⬜ **The transport's commands, applied where the transport is** *(`crates/clausters-server/PLAN.md`, Future directions)*. To evaluate, not scheduled: the one
  `match` has a value of its own.

- ⬜ **From a performance to a page, the `Q` track**
  *(`crates/clausters-notate/PLAN.md`)*. A module of its own: beats,
  quantization, meter, voices and spelling as separate operations, today's
  reading as the assembler and its heuristics as the baselines. `Q0` (the
  module's documentation, with its bibliography) and `Q1` first; the roll's
  conversion (`X35.7`) uses the baselines until a method beats them.

- ⬜ **The D track's spectral half — the hand that edits data**
  *(`crates/clausters-gui/PLAN.md`, "D track")*. `D1`–`D4` and `D8` shipped (the grabbable
  sample, the draw mode, the two-axis marquee, copy/cut/paste, the editor opening
  an element as a signal view). What is left is spectral: the selection the
  `select_box` step already declines to answer, the lasso, and spectral drawing
  and resynthesis — the last of which is **experimental** in the `G20f` sense,
  promoted or dropped on what it sounds like. It needs the A track's descriptors,
  which shipped with that track (`crates/clausters-gui/PLAN.md`, A track) and are what
  the spectral half is read against.

- ⬜ **The P track's phase B — the patcher becomes an editing surface**
  *(`crates/clausters-gui/PLAN.md`, "P track")*. Phase A is complete at both levels: a
  `GraphDef` and a `SynthDef`/`FaustDef` each have an autonomous read-only view,
  decoded headlessly, laid out by the host. Phase B is two milestones that are
  **deliberately not designed yet** — the editing and authoring surface, and where
  a patch lives when the window closes — and the plan records what the E track
  changed under them (there is no `patch` type any more; the gestures ride the
  shared machine; the eye pass is part of closing it) plus the third persistence
  option the host grew while the track was paused.

- ⬜ **The free arrangement plane (the blueprint view)** *(`crates/clausters-gui/PLAN.md`,
  Future directions)*. A **second kind of multitrack**, explicitly not a milestone
  of the one that shipped: it shares characteristics with the lane stack and its
  model differs structurally, so it is still to be defined and planned.

- ⬜ **More than one owner of the same document**
  *(`crates/clausters-document/PLAN.md`, Future directions)*. A track of its own
  if it is ever opened, and recorded so that the single-owner assumption reads as
  a deliberate floor rather than an oversight — it is what keeps operational
  transformation and CRDTs out of a design that does not have the problem they
  solve. **Related:** "Staleness per node rather than per document" in the same
  list is its seam, and gives nothing until this exists.

### The larger questions, and the plans' own Future directions

Named, not enumerated: each is written where it belongs and is read there.

- **What the *second* document is — the application's, as against the
  arrangement's** *(`crates/clausters-document/PLAN.md`, Open decisions)*. It is
  **open and undefined** by intent, it decides what the crate is for as much as
  what it stores, and it is not work to schedule. Nothing above waits on it; it is
  named so its absence reads as a decision. The `Session`/`Document` naming pass
  waits on it, and so does where a widget's left-behind value is saved.
  **Restated 2026-09-06, because the turn changed the question without answering
  it:** there is no longer one document with a second beside it. `O24` names
  three applications and `O21`(c) names their documents - the multitrack's
  session, the audio editor's, the analysis layers of the audio editor, the score
  editor's - so what is open is now *what they share*, which is the same decision
  seen from the other end.
- **An application inside another, so an application is also a composed
  widget** *(`crates/clausters-document/PLAN.md`, Future directions)*. What would
  let the notes editor (`X3`) stand inside a multitrack or a script's window, as a
  composed widget. Nothing about it is designed: a subtree rather than a window,
  ids a parent hands a child, events routed to the application that owns each
  widget, and who answers a key when applications nest -- a window's own keys
  are built (its `keys` scopes), and nesting is what is left of them.
- **The remaining "Future directions"** of each plan — the server's (release builds tuned for size, never at the cost of speed; a UGen's builder never takes the name of a client function; a long take
  played out of the pool -- a seek, and a join over files; a play that
  runs backwards; per-output
  and intra-SynthDef latency; the def selector over persistent plugin
  bindings; what an effect is, behind `mt.fx`; the mixer's free routing,
  pre- or post-fader sends, tracks wider than stereo and a silent track that
  costs nothing; MIDI 2.0 from outside the server; a GraphDef that carries
  its buffers; plugin formats and platforms after the Linux reference host;
  a generic editor that carries the node's own verbs; a buffer position
  wider than a signal, which `Phasor` into `BufRd` and `BufWr` still needs),
  the GUI's (subpixel antialiasing of text where the desktop asks for it;
  a steady goniometer; a Tauri wrapper, only a possibility; the page's clipboard
  reaching the browser's; a selected staff edited by its line count; a paste
  that could make tracks), the web client's (type-safe GuiDef/def schemas, a
  remote-server standalone page, native plugins and the in-page engine), the
  Python client's three open questions, the document crate's (an interpreter
  inside a standalone host; a region's level on the top of its fade
  trapezoid; what replaces the refused join over overlapping boxes; the host
  keeping the pile; a master in the multitrack's view; and, among its open
  decisions, what a version means across a load), and the applications'
  (a process edited in a panel of its own, the gain envelope first, which
  needs planning to be general; time-stretch from a clip's edge; what a bare
  window leaves to its handle;
  a box of notes that chooses its synth; a roll's tempo and barlines as
  parameters; the score
  editor's editing rules as modules; what a score editor's hand expects and
  this one has not; dynamics as a model of the instrument and of hearing; a
  glissando that arrives without a new attack). Every one of them carries its
  own checkbox in its own plan.

---

## Revising this file

Reordering and re-sorting is expected and is the point: an entry moves between
sections when a decision is taken, when a review turns a design into a fix, or
when a track is opened. What must not happen is content migrating here — a
milestone that grows a decision grows it **in its plan**, and this file keeps
naming it. **A rewrite erases what has been done**: closed work leaves no line
here, because the plan's checkbox and the git history already say it shipped, and
the only thing this file is for is what is still ahead.
