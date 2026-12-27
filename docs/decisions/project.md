# Build, release and the project's conventions

Part of the [design record](../decisions.md), whose index lists every
entry's title.

## Source files are ASCII; the books are not

Code, comments, doc comments, docstrings and the strings an application prints
carry no character above U+007F. The sweep that made it true (2026-09-19)
replaced about 13 000 of them: 12 736 em dashes, then the arrows, ellipses,
middle dots, minus signs, square roots, superscripts, subscripts and Greek that
formulas in comments had reached for. `tests/ascii.rs` keeps it that way.

**Why not everywhere.** The books keep their typography, and the split is not
taste. A book is read **rendered** — mdBook has already chosen the font and the
width, and an em dash there is a typeset em dash. A source file is read in
whatever the reader has: a terminal at an unknown encoding, a diff in a
pager, a `grep` pattern typed by hand, an editor whose font has no glyph for
U+2212 and draws a box. The character costs the reader something and repays it
only in a medium the source file never reaches. A docstring is the interesting
case and it lands on the source side: it is published into a book, but it is
read in the editor first, by whoever is changing the function.

**Where the character stays.** Not every non-ASCII character in a source file
is typography — in some of them it is the data: the font's glyph table is
keyed by the character each arm draws; the dead-key composition docs name the
marks they compose; a caret test needs a letter that takes two bytes; the OSC
utf8 vector exists to carry one. Those files are listed **one by one, with the
reason**, in the test's `DATA`, and a second test fails if a listed file turns
out to be all ASCII after all — so the list cannot quietly become a place
things are parked. Where a glyph must reach a screen from otherwise ordinary
code, it is written as an escape (`"\u23FB power"`), which the web client's own
HTML was already doing with `&#9211;`.

**Why a test and not a habit.** The em dash had been the house style in source
files for the project's whole life, and the same day this was decided, one
change had been committed with both spellings in it — the mark is invisible
until someone looks for it, and no formatter, linter or compiler reads prose.
A rule about characters is exactly the kind a test can hold and a person
cannot.

## Package SemVer is decoupled from the binary ABI counters

Compatibility is tracked by **two monotonic integer counters** —
`ABI_VERSION` (the shm segment layout + embed C ABI) and `CORE_ABI_VERSION`
(the core FFI surface) — not by the package's SemVer. A release bumps a counter
only when *that* boundary changes incompatibly, and both are advertised by
runtime calls (`clausters_abi_version()`, `clausters_core_abi_version()`) that a
peer checks on attach/load, refusing to connect on a mismatch.

**Why.** A binary boundary needs a check that an *already-compiled* peer can make
at runtime, before it trusts a single byte of layout — SemVer strings cannot do
that job, and the two boundaries evolve on independent cadences (by 0.11.0 the
core FFI is at v68 while the embed/IPC ABI is at v11). A monotonic integer per
boundary is exactly the scsynth plugin-ABI lesson: every binary seam is
versioned and verified where it is crossed. SemVer is left to govern the
*package* — what `cargo`/`pip` resolves — where it belongs.

**Where the package's number is written** is a separate question, and it had the
same shape as the drift this section exists to prevent: one number, ten files,
one checked pair. The crates inherit `[workspace.package].version` now, the five
manifests that cannot inherit anything are written by `scripts/set-version.sh`,
and `tests/versions.rs` fails when any of them disagrees — including when a
crate writes its own number instead of inheriting, which is how the next one
would drift. The two ABI counters are deliberately *not* in that machinery: they
are not the package's number and do not move with it.

The one **linkage** rule keeps them from drifting into contradiction: a release
that bumps either counter must also bump SemVer's breaking tier (the minor while
the major is `0`, per standard pre-1.0 SemVer where the minor acts as the major;
the major once at `1.0`). The reverse is not required — a minor can ship purely
additive source-API work without touching either counter.

**Amended 2026-09-19: no number here is a distance, and none of the three is
the last tag's plus one.** This entry used to argue that a counter measures
"distance, not history" — that a boundary changing twice before shipping should
*amend* the first bump rather than add another — and the release rules grew a
matching clause for SemVer, that the breaking tier moves exactly once per
unreleased cycle. Both halves were wrong, in the same way and for a reason each:

- **The counters are read by equality and nothing else** (`header.abi_version
  != ABI_VERSION`, `got != CORE_ABI_VERSION`). Nothing subtracts, orders or
  counts them, so "distance" was a quantity with no consumer. Amending instead
  of bumping also costs something real in this checkout, where the staged
  `_bin`/`_libs` copy wins over `target/`: a counter that moved turns a stale
  staging into *"speaks ABI v21, this binding v22"* on attach, while under the
  amend rule both sides read the same number all cycle and the same staleness
  surfaces as a missing symbol at some later call site.
- **A number never tagged is not a release skipped.** The argument against
  passing through versions was that it "tells about releases that never
  existed" — but an invented release is a second *tag*, not a number the tree
  passed through. The version in the tree is the **development version**: what
  a tag would publish if one were cut today. Nobody resolved, installed or
  depended on `0.9.0` or `0.10.0`, so nothing was burnt by them; `0.11.0` is
  simply the development version after them, moved for the volume of change
  since `v0.8.1` and not for any boundary. What has to hold is that the
  sequence increases and never reuses a number already tagged.

So all three numbers are checked the same way — **that they differ** from what
the last tag carried — which is exactly what the linkage rule above triggers on,
and all any consumer reads. What the amend rule was really defending is the
sentence that opens this entry: the seam is described by where it *is*, not by
how it got there. That survives; the arithmetic it was dressed in does not.

The mechanical release rules live in the `release-versioning` skill; this entry
is the *why*.

## Docstrings are Google-style Markdown: markup a reader has to skip is a cost

Python docstrings are read twice, and the *first* read is the one that decides
this: in the source, by whoever is editing the function. Sphinx/RST field lists
and roles (`:param x:`, or `:class:` wrapped around a symbol) pay for their
structure in characters
that a human has to look past on every read — colons, role names, nested
backticks around what is otherwise an ordinary sentence. Google-style sections
plus plain backticks say the same thing with markup that reads as prose. So the
convention is **Markdown, Google style, no RST** — the rule that keeps
`clients/python/docs/build.sh` and the rustdoc honest is a consequence, not the
reason.

The toolchain agrees, which is why the choice costs nothing: nothing in the
chain speaks RST. The two books are mdBooks, the client's API page is generated
by pydoc-markdown (a static AST parse emitting Markdown), the Rust reference is
rustdoc. An RST role here is not "less supported" — it is inert text that lands
verbatim in the published page.

**Cross-references fall under the same rule, and cost more than they look.** A
reference only means something after a resolver has run: it needs a symbol table
plus a URL scheme for the output. Move a symbol or change generators and it
breaks — which is why the two books deliberately cross-link by their Read the
Docs URLs rather than by symbol resolution.

The consequence is sharper when the reference sigil is a character that occurs
in ordinary prose. pydoc-markdown's own `#name` syntax (neither Markdown nor
RST, a third thing) is matched by `\B\#`, so the quote in `"#rrggbb[aa]"`
satisfied it; nothing resolved, and the fallback **rewrote the text** — dropping
the `#` and injecting backticks inside an already-open code span — so the
published reference documented the color format as `"rrggbb[aa]"` in all four
places it appeared. The source was fine; only the artifact was wrong, behind one
build warning. `#` is everywhere in this domain (hex colors, shell comments, the
C preprocessor, anchors, issue numbers), so the collision was a matter of time.
The `crossref` processor is therefore **not** in `pydoc-markdown.yml`: removing
it changed exactly those four lines out of a 351 KB page, so nothing was relying
on it. The general form: a docstring should mean the same thing read raw,
through `help()`, or rendered — and a syntax that only resolves in one of those
does not merely fail to link when it misfires, it edits your prose.

## Publishing is a step, and a checker stands in for rehearsing it

The npm package is built, tested and installable from a checkout long before it
is published, and the publication itself is deliberately a later step. The risk
that creates is that publishing is the one operation nobody rehearses: its
mistakes — a tarball carrying the emitted modules but not the wasm bundles
`build.sh` stages beside them, a `version` that drifted from the crate's, an
`exports` entry pointing at a file the `files` list leaves out — are invisible
here and only surface in somebody else's install.

So the check runs now, twice: `tools/check-package.mjs` is what `prepublishOnly`
runs, and `tests/package.test.ts` runs it in the ordinary suite along with a
read of what `npm pack --dry-run` would actually ship. The version rule it
enforces is the repository's — package, crate and wheel are one release, one
SemVer — while the binary ABI counters stay separate, as they are everywhere
else.

## A cost gate compares two runs, not a number, and its threshold is measured

The R track's invariant is that a refactor closes with a before/after
`crates/clausters-server/examples/bench.rs`. That is a step a human remembers, and a check that depends
on someone remembering is one that eventually is not run — so it became a CI
job. What the job is *not* is the obvious design.

**Committing a baseline number does not work.** `ubuntu-latest` runners are
shared and virtualized; 10–20% swings between runs of identical code are
ordinary. An absolute threshold against a stored number fires on the weather,
and a gate that cries wolf is ignored, which is worse than no gate. So the job
builds and benches the **merge base** and then the head *in the same job on the
same runner, back to back*, and compares those two. Both measurements share the
machine, the thermal state and the noise; the ratio means what the absolute
values do not. The cost is one extra release build per pull request.

**The thresholds are measured, not chosen, and they differ per metric** —
because the metrics do. Three runs of an identical build, compared pairwise on
this machine:

| metric | median | worst |
|---|---|---|
| `x_real_time` (210 comparisons) | 0.5% | 5.6% |
| `peak_block`, aligned, ≥32 voices | | 21.0% |
| `peak_block`, staggered, ≥32 voices | | 34.6% |
| `peak_block`, one voice | | **251.8%** |

So throughput is gated at 10% and the peak block at 50%, each roughly twice its
observed worst case: loose enough never to fire on noise, tight enough to catch
the cliff the gate exists for — a lost inline, an allocation that crept into the
block path. A 3% drift is invisible to it on purpose.

The last two rows are why some measurements are **reported and never gated**.
The spectral peak at one voice is a single hop's spike, and two runs of the same
build differed by 250%: it is not a measurement. The *staggered* peak is worse
in a more interesting way — it measures whether two chains' hops happened to
collide this run, which is exactly what the stagger exists to scatter, so its
variance is the feature working. The **aligned** peak is the deliberate worst
arrangement (every chain hops on the same block), which makes it a property of
the code, and it is the one that is gated. The Faust rows carry whatever the
LLVM JIT decided that run, and the worker sweep reads the machine's core count;
both are printed and neither can fail a build.

**A gate nobody has seen trip is a gate nobody knows is wired up**, so it was
verified in both directions before landing: three identical runs pass in all
three pairings, and `#[inline(never)]` on two hot bus accessors turns eleven
gated rows red at once (`default/1` −10.8%, `sine/ugen/1` −16.2%, the aligned
512-voice peak −49.5%).

## The two vendored wasm artifacts are built by the release, from three pins

*2026-08-27.*

`libfaust-wasm` and `verovio.wasm` — the Faust compiler a page JITs a def with,
the engraver it lays a score out with — are the only things a page loads that are
not compiled from this repository's sources. Both were built on a maintainer's
machine and staged by `clients/web/build.sh`, which left the packaging half open:
CI grows an Emscripten leg, or the artifact is fetched from somewhere and pinned
by digest.

**Fetching was never actually available**, and that is what settles it. There is
a published build of each, and neither is the one we need: npm's `verovio` is a
different build of the same version, and `@grame/faustwasm` binds the Faust
*source* API only — not the Box and Signal APIs, which `third_party/faust-wasm-bindings.patch`
adds so that the one JSON interpreter (`faust::boxes`, `faust::signals`, in Rust)
drives the same compiler in a tab as in a window. A def built with the box API
would compile in a window and fail in a tab. So the artifact is ours, somebody
has to build it, and "pinned by digest" would only ever pin *our own* build —
which is the pin file, not a digest.

**The cost of leaving it on a laptop was measured and it was not hypothetical.**
`package.json`'s `files` lists `dist/`, and what is not in `dist/` is not
published: `publish-npm` built the package in a runner with no SDK, `build.sh`
printed its two `note: vendor/… missing` lines, and the published package shipped
**with no compiler and no engraver**. It installs, it loads, it plays — and then a
FaustDef will not compile and a score will not engrave, on the user's machine.
That is the quietest failure in the package.

So: **the release builds them**, through `.github/actions/wasm-vendor`, the same
restore-or-build composite already proven for the two native libraries, running
the same vendored recipes a maintainer runs. And **`tools/check-package.mjs`
requires them**, so the silence cannot come back: a tree without them is not
publishable, while a tree without them is still perfectly developable — nothing in
`src/`, the suites or the smokes reaches either artifact.

Two consequences worth naming. **The SDK is pinned** (`third_party/emsdk.pin`,
read by both recipes and by the composite's cache key): these artifacts are almost
entirely toolchain output, so an unpinned `emsdk install latest` meant the
published package was built by whatever resolved that morning — and two of the
five departures `build-faust-wasm.sh` documents exist precisely because a current
emcc changed under the pinned Faust's build files. **CI does not build them**: the
two builds are ~20 minutes cold, `ci.yml`'s smokes reach neither, and a page that
wants the compiler is a manual test either way. The cache key is the three pins
plus the recipes' hashes, so a repin or a flag change moves it with nothing to
keep in sync in the callers.

## The work has no name, so the prose names the structure

*2026-09-17.*

"Piece" named no structure and stood for whichever one a module happened to
hold, some four thousand times across Rust, Python and TypeScript: a
`Multitrack` in the projection and the editors, the transport's axis in the
server and the shm segment, a tempo map's owner in the clocks, a fragment of a
split note in the notation model, and the work in general in the books. A
reader had to decide, every time, which of those was meant -- and the code did
too, which is how `HeadClock::Piece` came to name the transport and
`edit::Piece` the multitrack in the same tree.

The rule is the one CLAUDE.md already stated for "material": **name the
structure**. So the word is retired, in both senses. "The piece" is not a term
of art here, and neither is "the composition": no structure is the work, so the
prose names a `Multitrack`, a `Timeline`, a document, a session, a take, a
score, a pass, a part. A sentence that resists the substitution is a sentence
that did not know which one it meant, which is what the rename was for -- and
several did not: the `PlayheadSync` modules alone used the one word for the
transport, the pass in flight and the multitrack a playback sounds, three
paragraphs apart.

**What moved on the wire**, since a word a client types is not prose:
`/gui_headClock` takes `"transport"` where it took `"piece"` (with `--clock
transport`, and `--session` implying it); the editing request and outcome key
`piece` is `multitrack`; the mixer's graph is `clausters.multitrack.N`; the
transport row's controls are `transport_rewind`, `transport_play`,
`transport_stop`, `transport_clock`. The recorded vectors are regenerated with
them.

**The record keeps the old word.** `docs/history/build-log.md`, the `PLAN.md`
set and the entries of this file above were written when it meant something,
and a record that is rewritten is not one -- as with `buy`, which survives in
the plans for the same reason. Everything a reader types against, and every
page explaining it, uses the structure's name.

Plain English survives: one piece of code, a turn metered in pieces, a file
written in two pieces. What is retired is the *term of art*.

## The toolchain is pinned, and a new compiler arrives as a commit (2026-11-11)

**Context.** CI installed whatever `stable` was that day and the repository
had no `rust-toolchain.toml`. Every rustc release could therefore turn a green
tree red with no code change: a new lint, or an existing one widened, landed
on code nobody had touched, in whichever push happened to come next. The rule
that answered it was a discipline (expect warnings you did not cause, clear
them in a commit of their own), and it put the cost of a release on whoever
pushed first after it.

**Decision** (the user's, 2026-11-11).

- **One file names the toolchain**, `rust-toolchain.toml` at the root: the
  channel, the components the checks need and the wasm target. rustup reads
  it from any directory under the root, so the workspace, the GUI host, the
  editor application and the fuzzer build with the same compiler, on a
  developer's machine and in CI. The audit harness already pinned the same
  version for the same reason.
- **No workflow names a version, a component or a target.** A composite
  action installs what the file says and makes it rustup's default, which
  matters to the cost gate: it builds the merge base in the same job, and a
  base that predates the pin has no file to read.
- **The newest stable is tried weekly**, by a job that runs fmt, clippy and
  the libfaust-free tests with the pin overridden. It runs on a schedule and
  on demand, never on a push, so it cannot fail a change that did nothing
  wrong. When it goes red the pin is raised and what the new compiler reports
  is fixed in that commit.

**What it does not cover.** The web package's host with the applications in
it needs a nightly and keeps naming its own. A distribution's own Rust has
to match the pinned version, which `BUILD.md` says.

**The release profile was measured and left alone.** Thin link-time
optimization with one codegen unit, over the 88 gated rows of
`crates/clausters-server/examples/bench.rs` on one machine, two runs each way: the median throughput
moved by +0.8% and 0.0% against a run-to-run median of +2.9% between two
builds of the unchanged profile, with the same spread at both ends (about 8%
either way). It also made the release build a third slower. The dev profile
does change: line tables only, which made the tests of two crates 39%
smaller on disk and keeps file and line in a backtrace.

## The workspace is virtual, and the server is its default member (2026-11-12)

The root manifest was the workspace and the server's package at once. That
was the project's first shape, a server with a client beside it, and it
stopped being true: the server is one component among the document, the
applications, the GUI host and the clients, and nobody enters an application
through it. A tree whose root is the server's `src/` says otherwise to
whoever opens it, so the server is `crates/clausters-server` and the root
holds the workspace alone.

**The package is still `clausters`.** The directory takes the component's
name, the one the documentation already uses for the Rust server; the
package, the library and the binary keep theirs, so no `use clausters::` and
no command a user types changed.

**`default-members` is the server, and that is what keeps the commands.** A
virtual workspace with none makes `cargo build` and `cargo test` act on every
member, and cargo unifies features across what one invocation builds: the
GUI host turns `realtime` and `notation` on, which the def-family rows build
without. With the server as the one default member, a command with no `-p`
means what it meant when the server was the root package, in CI, in the
release and in the feature matrix alike.

**What a build gains is nothing, and that was the first verdict.** One
lockfile and one `target/` were already shared. The review that left this
out measured only that; what it changes is what the tree says.

## The two client books are one text (2026-11-15)

The web client's book was the thinnest of the three **by design**: it said
what the browser makes different and linked the Python book for the shared
model. Read against the Python book, that design had left it a different
book rather than a short one: whole chapters missing (sessions, defining
instruments, timelines, timing models), the shared ones ordered and
sectioned otherwise, and a reader of the web client sent to a book whose
every example is in another language. Linking out documents the model once
but not the surface the reader types against, and the non-divergence rule
is about the surface: the clients are one client in two languages, so their
books are one book in two languages.

**Written once, built twice.** The chapters both books share live in
`clients/docs/src/`; each book's page of the same name includes one, and a
preprocessor both books run (`clients/docs/shared_book.py`) keeps the book's
language of each example, its platform's paragraphs and its spelling of each
API name. Still two published books, one per platform, each with its own
reference generated by its own tool. Porting the missing text by hand was
the alternative, and it is how the two books drifted: two copies of one text
are kept in step by nobody.

**The pairing is checked, which is the point.** An example written in one
language alone stops the build, so "the same calls to the same API in the
same order" is read in one file, block beside block, instead of across two
books. A name spelled for the web that its generated reference does not
document stops it too, and so does a Python spelling left in the web
book's prose. What the check cannot read is whether the two blocks are the
same program; that is still read by eye, but now in one place.

**The cost is markers in the prose.** A shared chapter reads worse raw than
a single-language one: `{{alt A || B}}` for a call each language spells
differently, `<!-- web -->` regions, `{{api name}}` for a name. They are kept
few by writing the prose around the API rather than through it.

## An example's two blocks import the same names from the same modules (2026-11-15)

The decision above left one thing to the eye: whether a pair of blocks is
the same program. Compiling the web book's blocks for the first time showed
what the eye had let through. Where a Python block wrote
`from clausters.multitrack import Session, Span, View`, its TypeScript twin
imported `Session`, `Span` and `View` from the package root, where those
names are the audio session, a different span and the GUI view; where a
Python block imported a builder (`from clausters.gui import waveform`), its
twin reached it through a namespace (`gui.waveform`) or destructured one
(`const { waveform } = gui`). Every such pair rendered the same picture and
was a different program, which the non-divergence rule calls a divergence,
not a port.

**The web package's modules are the Python package's.** The web client
already mirrored the Python module tree in its sources; its `exports` map
now says so to a reader: `clausters/base`, `clausters/document`, `clausters/responders`, `clausters/render`,
`clausters/defs/pv_expr`, `clausters/gui/guidef` and the rest are the
modules of the same name, and the bundle writer is `clausters/bundle`, as
`clausters.bundle` is, rather than `clausters/bundle-writer`. A name a
Python module exports privately (`clausters._native`) was the wrong door in
the Python book too: the measurements the web client has in `clausters/data`
are now in Python's `clausters.data`, with the same shapes.

**The pairing of imports is checked.** `shared_book.py` refuses an example
whose two blocks import different names, or a name from different modules;
the names only one platform has (`loadCore`, `requestMidiPorts`) are listed
in `clients/docs/names.toml`. And the books' blocks are compiled:
`clients/docs/book_blocks.py` reads the Python ones with the client's
pyright and rules, and compiles the TypeScript ones with the package's own
`tsc` against its sources, declaring what a fragment assumes (an earlier
block's variable, a name the package exports) rather than failing on it, so
what is left is what a reader copying the block would hit. The errors that
stand are listed with their reason in `clients/docs/book_blocks.toml`.

## The document's structures are one module, named for the document (2026-11-15)

The decision above published the web client's modules under the Python
package's names, and one of those names was wrong in both: `multitrack`. A
module named after an application says that each application gets one, and
the structures in it are not the multitrack editor's alone. The tempo, the
meter and a span are any timeline's entries, and the session file is the
format every application's file shares. The other modules are named for
what they hold (`soundfile`, `seq`, `notation`), and so is this one now.
The module also split the document in two with no name for how the halves
relate: `clausters.document` applied an edit and `clausters.multitrack` held
the objects it was applied to.

**The structures are `clausters.document`'s**, in both clients and from one
door: the edit (`Document`, `History`, `Log`), the multitrack (`Multitrack`,
`Track`, `TakeLane`, `Region`, `Content`, `Fade`, `Automation`, `Marker`),
the timeline (`Tempo`, `Meter`, `Span`) and the session file. The four parts
are kept apart as private files beneath it (`_multitrack`, `_timeline`,
`_view`, `_session_file` in Python, `document/*.ts` in the web client),
which is where the crate keeps them too (`multitrack`, `session`, `view`).
`clausters.multitrack` and `clausters/multitrack` are gone, and the package
roots re-export none of these names: the web root had re-exported the
classes and the edit functions, which the Python root never had.

**The session file is `SessionFile`**, never `Session`. `clausters.Session`
holds a server, a clock and a GUI host; the file is a multitrack saved with
its source table and its windows' views, and has nothing to do with it, so
it does not share the name. The alias every caller had written to tell the
two apart (`Session as SavedSession`) was the symptom. Its window state goes
the same way: `MultitrackView`, beside `TrackView` and `TakeLaneView`, since
`View` is already the GUI's. The format keeps its words (`SESSION_FORMAT`,
the `session` key a window hands back): what is renamed is the class a
client types against.

The same day the file and its views were split by owner (the entry "A
session file is an envelope, and an application's contents are its own"):
`SessionFile` stayed the document's as the envelope, and the multitrack's
file and views moved to the applications as `MultitrackSession` and
`MultitrackView`.

## The symbolic score is `clausters.notation`'s, and the GUI keeps its views (2026-11-15)

The notation layer had been filed under the GUI (`clausters.gui.notation`,
`gui/notation/` in the web client), and most of it is no view: a `Score` is
read, edited, undone, written as MEI and engraved into a display list through
the C ABI alone, with no window and no host, and the sheet operations and the
reductions between `seq` and a score are data. It is the defect the
multitrack had, a structure filed under something that is not what it holds.

**The structure is `clausters.notation`** in both clients (`clausters/notation`
in the web package): `Score`, `engrave`, `svg_to_display_list`, the sheet
operations and the MEI reductions, as the crate it shells is
`clausters-notation`. **The GUI has no notation module**, because no other
widget has one: what a score's page needs on screen sits where its peers do.
`score_view` and `page_json` are builders of the `score` widget and live in
`guidef` beside it, and the page's playback cursor is
`PlayheadSync.for_score`, a constructor of the transport every timeline view
uses. A method rather than a free `playhead_sync` in `gui.playhead_sync`,
since a module and a name in it cannot share a word (the reason `View` left
`clausters.gui.view`). The applications keep their handlers in
`gui.editing`, the score editor's included.

## A session file is an envelope, and an application's contents are its own (2026-11-15)

The session file was the multitrack's and nobody else's: its type held the
tracks, the windows' views and where a pass ends beside the source table,
its metadata named the multitrack and its reader refused any other
application. That shape gave a second application with a file of its own
two ways in, and both are the defects this project names: a second format
beside it, or its fields added to the multitrack's.

**The file is split by who owns each half**, in the crate and in both
clients. `SessionFile` (`clausters_document::session`, `clausters.document`)
is what every application's file holds: the format and its migrations, the
application the file belongs to, the general tree, the source table, the
provenance, and what a save mid-edit means. Everything else at the top level
is its `contents`, carried as written. `MultitrackSession`
(`clausters_apps::multitrack::session`, `clausters.gui.editing`) is the
multitrack's file: it reads its tracks, its views and its end out of those
contents and writes them back, and refuses a file another application's
metadata names. The JSON does not change and neither does `SESSION_FORMAT`,
so every file written before opens as it did; the keys only come out in
another order.

**The views go with the application.** A `MultitrackView` is a window's
state and changes nothing that plays, so it left the document crate for
`clausters_apps::multitrack::view` (`clausters.gui.editing` in the clients),
and the presentation every application shares -- the catalogue of pictures,
the layer stacks and the gestures that are not edits -- for
`clausters_apps::view`. The document crate now holds no presentation.
`End` stays in the document: the editing crate's playback reads it too, and
it is no window's state.


## A module exports the same names in both clients, and what only a platform has is a module of its own (2026-11-15)

The modules had the same paths in both clients and different contents. The
web root alone exported some eighty names the Python root did not: the
in-page engine and host, the OSC codec, the bundle mount, the custom
elements, the clocks' tickers, OPFS, every class of `clausters.base`, and
the `Node` and `Transport` of `defs`. `clausters/defs` exported every UGen
flat where `clausters.defs` names a selection and keeps the catalogue in
`clausters.defs.ugens`; `clausters/gui` re-exported all of `guidef`; and
helpers each module shared with the package's others (`resolveHost`,
`renderScore`, `editingIntake`, `TRIMMED`) were names a program could
import, where Python keeps the same helpers under an underscore. A reader
of one client's import line could not tell what the other's would be.

**A module's surface is declared, and it is the same list in both
clients.** Every public Python module declares `__all__`; the web module of
the same path exports the same names, spelled for TypeScript.
`clients/web/tests/names.test.ts` holds each web subpath to the vector
`gen-names-vectors.py` writes from the Python modules, so a name added to
one side fails until it is in the other or its difference is decided. A
name a module shares only with the package's other modules starts with an
underscore in both clients, and the check skips it.

**What only one platform has is a module of its own**, and nothing outside
it is the platform's alone: `clausters/page` (the engine and the GUI host
in the tab and the links to them, the core's loader, the OSC codec the
engine is spoken to with, the tickers that wake a clock in a tab, the
browser's MIDI ports, where the engraver is loaded from, the bundle mount
and its elements, and the page's storage) beside the Python client's
`clausters.ipc`, `clausters.launch` and `clausters.config`. The root
exports `page` as a namespace, as the Python root exports `ipc` and
`launch`.

**The differences that remain are listed in `clients/docs/names.toml`,
each with its reason**, and the vector refuses an entry that names nothing:
the platform's names inside a shared module (the Python transports over
UDP, TCP and the embedded library, the errors of a native library and of
the shared memory); the Python classes TypeScript writes as types (the
records of a reply, `ServerOptions`, `Destination`); and the functions
TypeScript has where Python has a method, an operator or `isinstance`
(`formatNodeInfo` for a record's `__str__`, `tempoEnv` for
`TempoMap.env`, `add` for an operator with the constant on the left,
`isExpr`). The shapes are `docs/bindings.md`'s, "The client surface".

Bringing the two to one list moved names, and every one went to where the
Python client has it. Some had been in only one client and now are in both:
`AllocationError` in Python, raised where an id space runs out, and
`RenderError` in the web client, thrown where the engine refuses a render;
the six file writers of `guidef` and `Peaks.update` in the web client;
`log` as a module of both roots and `AppClock` in both `base` modules.
`WsConnection` is `OscWsInterface`. And a page's host now reads a widget's
`path` or `cache` from the page's storage before it fetches it, so a file
the web client wrote there is drawn by name, as it is from a disk.

## A session is a running one, and a file is a document file (2026-12-04)

"Session" named three things: the clients' `Session` (a server, its clocks and
its random context, in memory), the code editor's interpreter and a
multitrack's file. The entry about the clients' modules gave the file's class a
name of its own, `SessionFile`, and left the word everywhere else, so a book
said "the session's folder" for the folder of a file. A project, a work folder
with files of several applications, made it untenable: two words for a folder
of work, one of them also an environment.

**A session is a running one, and no file is one.** The envelope is
`DocumentFile` (`clausters_document::file`, `clausters.document`), its version
`DOCUMENT_FORMAT`, and the multitrack's is `MultitrackFile`
(`clausters_apps::multitrack::file`, `clausters.gui.editing`). Prose says "a
multitrack's file" and "the multitrack's folder", or the document file where
it means the envelope. The wire's words moved with it: `open` takes a `path`,
the `snapshot` query answers what a window holds, under `file`. No alias is
kept, as none was before. **The JSON is the same**, `"lifetime": "session"`
included: those are the words of files already written, and a format is not
renamed for a class.

**A file is written with its application named.** `DocumentFile` with no
metadata was written as the multitrack's and opened as an empty one, because
the rule that reads a file older than the field was also what wrote a new one.
The default stays for reading, and writing without a name is refused.

**`project` names the folder and no method.** The door an undo writes a
structure through was `project(structure, payload)`; it is `apply_payload`
(`applyPayload`), which is what it does. The crates' `Projection` is a
projection and keeps its name.

## A project is a folder with a file of its own, and one that is named must hold it (2026-12-04)

A project could have been any folder with a `clausters.toml`, or one with a
`[project]` table in it, and needed no file more. It has one,
`clausters-project.json`, because the configuration is the user's and no
program writes it, while a project is made by a program, which would have had
to edit a file with somebody's comments. It also keeps every folder that has a
configuration today out of it: its defs go on being kept where they were. And a
typing error in the configuration cannot change which store a def is sent to.
A project's own file that cannot be read is said, and its folder is a project
all the same, for that reason.

**A folder that is named is refused when it holds none**, by `--project`, by
`$CLAUSTERS_PROJECT` and by a client's argument. Taking it as no project would
send its defs to the user's store without a word, and making it one would turn
a misspelled path into a folder.

**A script is in the project of its own file**, and then of the working
directory. A server has only the second, and a program launched over a file
only the file's folder, so for a script the two were both candidates: the
file's goes first because a script is run from anywhere and its takes are
beside it. What the script launches is told the folder found, so the two never
differ by where they were started. Its `clausters.toml` is searched from the
working directory as before, unless a project was found, which is then where it
is searched from.

**Changing the project of a running host closes the applications' windows.**
They share one engine, and the engine's defs are the project's. The documents
of a client that the host holds nothing of, a code editor's files among them,
are the client's to ask about, so the host's question is over its applications
alone.

## A relative path in a command is the client's, and one in a def is the def's (2026-12-04)

A client sent the paths it was given, and the process at the other end read
them against the folder it had been started in. That was the script's own when
the script launched it, and another one when it was running already, so the
same line worked or not by who had started the server.

**The client makes it absolute**, because the client is the one that knows its
folder, when the process is on this machine: over loopback, a segment or an
engine in the process. A server on another machine gets it as typed, since an
absolute path of this disk means nothing there, and so does an offline score,
which is rendered where it is run and is compared between machines. A page has
no folder of its own, and a relative path there is read from the root of its
storage.

**What a def or a GuiDef names is left as written**: a `disk_in`'s file, a
waveform's `path`. A def is not a command but a thing that is kept, in a
project among other places, and a folder written into it when it was sent would
tie it to one machine. A script that wants one of its files there says which
(`project.path(...)`, or an absolute path).

## What a multitrack keeps is in the project of its file, whatever project the program is in (2026-12-04)

A multitrack owns a folder, the `audio/`, `sequences/` and `peaks/` beside its
file, and in a project that folder is the project's. The project could have been
the one its host is in, which every application already has. It is the nearest
one above the file, because the same file is written by a window of any host and
by a client's `save`, and where its takes go cannot depend on who saves it. A
multitrack with no file yet has only its host to go by, and takes that one.

Inside a project every path is written from the file, with a `..` for each
folder up, and outside it whole. The alternative, a path from the project's
root, would be read by nothing that is not in the project: the file opened by
itself would find none of its takes.

**A save writes over a sequence's file only in `sequences/`.** Outside a project
the rule is the file's folder, which in a project would take in the rolls and
the scores the user keeps anywhere in it.

## A sequence for the server has a file of its own, and no save converts (2026-12-04)

A roll saved a sequence for the server, the one that states no MIDI spec, as a
Standard MIDI File, the spelling every reader has. What it opened again was
another sequence: without the `instrument` each note names, nor any key of
theirs MIDI has no word for, and in another format. It was the one structure an
application edits that its own Save lost.

Its file is the envelope every application's document is in, with `notes` as its
application, so there is no second format to migrate. It is `.json`, like the
multitrack's, and not an extension of its own: what a file is, is told by what
it holds, as a MIDI file is told by its header, and a reader of either refuses
the other's by name. Writing MIDI is a conversion, as going to notation is, with
a verb for it.

## An OSC score is a render's instructions, not a sequence's file (2026-12-26)

A session was to point at an OSC score for each of its sequences for the
server, as it points at a sound file or a MIDI file, since that is the server's
own offline format. It was dropped when what a score keeps was written out. **A
score is a list of commands at times**, made for an offline render: it has no
place for a beat, a tempo, how a pitch or a length was written, which note goes
on into which, a curve, a marker or a page. A sequence saved as one would come
back as another, which is what its own file was made to end. And a score holds
what no sequence is about: any command at all, the defs and the buffers of the
render among them. So neither is the file of the other, a sequence no file
holds stays in its session, and no save writes a score.

**They are converted, both ways, by a verb each** (`to_osc_score`,
`from_osc_score`), as a sequence goes to a MIDI file and to a page, and each
says what it leaves out. The rules are `clausters_editing::osc_score`, over the
render of a note, the pedal and the curves a client plays by.

**Reading a score back, a note is asked of the render and not recognized.** A
synth started and released becomes a note only when that note, rendered, is the
very messages it was read from; anything else stays an event with its message.
A list of what a note's messages look like would drift from the render that
writes them, and one it matched wrongly would change what is heard. For the
same reason a synth another command names stays commands: a note has no node id
for that command to find.

## The project's folder is listed again, not watched, and the disk keeps what is in it (2026-12-04)

The code editor's tree could have watched its folder through the platform's
notifications. It lists again the folders it has open when its window comes to
the front, after a save and after an evaluation, which is when the files change.
That costs nothing at rest, needs no library per platform, and is the same in a
page, whose storage notifies nobody.

It makes folders and renames, and deletes nothing on the disk, which the
desktop manages. In a page, whose storage no other program reaches, it does.

**Changing project leaves the open tabs alone.** They are files and belong to no
project, so there is nothing of theirs to ask about; what is in a project is the
session, which starts again, and the applications' windows, which close.

## A page keeps its defs at its storage's root, and its engine keeps them through a copy in memory (2026-12-04)

A page's engine kept no def and its GUI host kept GuiDefs at the root of the
storage, where the files a page names are. A project needs the engine to keep
them, and a page in no project then needs a folder for the user's layer: it is
that same root, beside the GuiDefs, so the host and the engine go by one rule
and nothing a page had written moves.

A page is in no project until it says one. Natively the project is found from
where the program is, and a page is nowhere: searching its storage for one would
pick among works the page was not opened for.

**The engine runs in an AudioWorklet, which has no storage and may wait for
nothing.** The store could have been written again over messages. It is the same
store, over the one door its files already go through, answered there from a copy
of the data folders in memory: they hold a few hundred small records, read before
the first packet is served, and each change goes to the worker that has the
storage. The cost is that two engines of a page do not see what the other keeps
until one of them starts again. The applications' engine is on a thread that may
wait, so it reads the storage itself and has no such copy.

**A reply waits for the write before it.** `/done` natively says the def is on
the disk, and a script that sends a def and then reads its record, or reloads the
page, would otherwise depend on a race.

**A folder leaves the page as a zip with its files stored as they are**: a
browser's download is one file, and what a project weighs is its sounds, which
deflate hardly makes smaller.

## The GUI host is documented in the workspace's book, not in a book of its own (2026-12-13)

With its element trait, registry and tree builder public, the GUI host has
readers of its own: a program that links `clausters-gui`, and an author who
writes an element for it. Their material had no book: the wire is in the
workspace's book, how a script drives a host is in the client books, and how
the host is built is `docs/architecture.md`, which is development
documentation.

**It goes in the workspace's book, under "Library & Embedding"**, beside
`using-as-a-library.md` and `ipc.md`. That part is already for a program that
links a crate of the workspace, and an element's author is that reader: the
host not being a language client does not matter, since the book was never
only the server's. The wire reference stays where it is, and the author's
guide links it inside one book rather than across two.

**Not a book of its own, for what it would hold.** What has no home is the
author's guide and a page on linking the host (its features, `standalone`,
opening a window). A book needs its own `book.toml`, ReadTheDocs project and
entry point in the code editor's documentation viewer, and a book that thin
reads worse than a section. The editor's manual is a book named by what it
documents, so a host book would break no rule; it is not one because the
manual has a chapter per application and a reader of its own, and this
material has neither yet.

**A section can become a book later; a book is not cheaply folded back**,
since its published URLs go with it. If the host's own pages grow, they move
out then. The client books keep their GUI chapters, and the host's
configuration page stays in the Python client's book, where a script's reader
finds it.
