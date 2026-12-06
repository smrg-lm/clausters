# Clausters

A real-time audio synthesis server in the style of SuperCollider's scsynth,
written in Rust and controlled over OSC (UDP, default port 57110).

- Forward roadmaps and milestones: `crates/clausters-server/PLAN.md` (server), `clients/python/PLAN.md`,
  `crates/clausters-gui/PLAN.md`, `clients/web/PLAN.md` (client/GUI/web tracks) and
  `crates/clausters-document/PLAN.md` (the document: the arrangement's model, the
  edit vocabulary and the edit log, shared by every client and by the
  `standalone` host) and `crates/clausters-apps/PLAN.md` (the applications over
  the document, each written once: the audio, notes and score editors after the
  multitrack) and `crates/clausters-notate/PLAN.md` (from a performance to a
  page: beats, quantization, meter, voices, spelling), all in English — a
  roadmap plus a checkbox status per milestone, not an expanded completion
  narrative.
  - **`ROADMAP.md` (root) orders them and defines nothing.** It says which of
    the milestones already written in the `PLAN.md` set is taken next and why
    that one first, naming each by its own label. A milestone's content, its
    decisions and its acceptance are only ever in its plan; when the two
    disagree, the plan wins. Never move content into `ROADMAP.md` — a milestone
    that grows a decision grows it in its plan. It also orders work that is not
    a milestone: an entry of a plan's "Found by use" or "Future directions"
    list, named by its own title and by the plan that holds it.
  - **`ROADMAP.md` is a temporary file and is a record of nothing.** It holds
    one working sequence over what is still pending, gathered from the several
    plans it is distributed across — so **rewriting it erases what has been
    done** and reorganizes only what is left. A closed phase leaves no line
    there: the plan's checkbox and the git history already say it shipped. When
    the sequence runs out, the file goes away.
  - **A plan holds what is open.** A track whose every milestone shipped
    moves whole to its plan's file under `docs/history/plans/`, and the plan
    lists its heading under "Closed tracks", so a search for a closed
    milestone still starts in the plan. A ticked entry of "Found by use" or
    "Future directions" moves to the end of the same file. What stays is the
    standing design, the open tracks and the open entries of those two
    lists.
  - **An archived track is not edited, and new work on what it built is a
    new track in the plan.** A file under `docs/history/plans/` only
    receives what closes; nothing there is reopened, ticked again or
    extended. A milestone that continues a closed track is written in the
    plan under a heading of its own, keeps the track's letter and continues
    its numbering (after `G46` comes `G47`, never a second `G1`), and cites
    the archived heading it builds on, so the label still says which family
    it belongs to and the archive stays a record.
  - **Anything unresolved goes at the end of its plan, and carries a checkbox.**
    A gap found by use — an eye pass over an example, a path read while doing
    something else, a behavior that is correct and unclear — is written down the
    day it is found, in the plan's **"Found by use"** section (fixes) or
    **"Future directions"** (a design that is not a fix), both of which live
    *after* the tracks and after "Definition of done". Never inside the
    milestone that happened to be open, and never in a section of finished work:
    a pending item filed among done ones reads as done, which is how it gets
    lost. Every entry there is `⬜`/`✅`, so what is open reads as open without
    inferring it from where it sits. A fixed one is ticked **with the record
    of what was wrong** and moves whole, in the same commit, to the plan's
    file under `docs/history/plans/` ("Found by use: the entries that were
    fixed", or "Future directions: the entries that were done"), so the plan
    lists what is open and the record is kept where a search for it ends.
- The record of *what shipped* is the git history (clear commit messages); there
  is no separate per-milestone log. Non-obvious decisions and upstream-bug
  findings are curated in `docs/decisions.md` (ADR spirit): one page per area
  under `docs/decisions/`, and `docs/decisions.md` their index, which carries
  every title verbatim because everything cites a decision by its title. A new
  entry goes in its area's page and its title, linked, in the index. What each
  core ABI version changed is `docs/core-abi-versions.md`. The frozen historical
  journal is `docs/history/build-log.md`, no longer maintained.
- English documentation is **four mdBooks**: one per platform — server/
  workspace, Python client, web client — and **the manual of
  `clausters-editor`** (`crates/clausters-editor/docs`), the code editor and
  the applications it opens, what a hand does in each and what a script does
  with it; all Markdown and ReadTheDocs-deployed. Keep all four current: a
  change to what an application shows, its menus, keys or gestures, or the
  surface a script drives it with, changes its chapter of the manual, and the
  client books link to the manual rather than restate it. Where each book
  lives, how it builds, and how its API reference is generated (rustdoc,
  pydoc-markdown, TypeDoc) are in the `documentation` skill; doc comments in
  `clients/web/src` are TSDoc (`/** */`), never Rust-style `///`, which
  TypeScript tooling does not read. All four build locally in one command:
  `scripts/check-docs.sh` (optionally `server`/`python`/`web`/`editor` to
  pick).
  - **Docstrings and published docs are plain Markdown**: **no Sphinx/RST
    directives** in docstrings (no `:role:` cross-refs, no `:param:` field lists
    — use backticks / Google-style sections), and **no milestone labels
    (`Mx`/`Cx`/`Fx`/`Ux`/`Sx`/`Gx`) in any published doc, docstring, example or
    comment** — a label is a roadmap coordinate and means nothing to a reader;
    they live only in the `PLAN.md` roadmaps.
- **Closing a milestone always includes, whenever applicable**: code plus tests,
  a clear commit message, the `PLAN.md` roadmap checkbox updated, the developer
  documentation (`docs/architecture.md`, module docs) and the user documentation
  in `docs/` where the feature touches them, and a commented/explained example in
  `examples/` when the feature is user-facing. Add a `docs/decisions.md` entry
  **only** for a choice with non-obvious context — not a per-milestone
  obligation.
- **The examples are the manual test surface.** There is no separate smoke
  checklist: new human-audible/visual behavior is checked by ear and by eye
  through an `examples/` entry (`crates/clausters-server/examples/` for the server,
  `clients/python/examples/` for the client and the GUI), so an example that
  exercises the new behavior *is* the manual test, and keeping it runnable is
  part of closing the work. **How one is written — a closed script, a `# %%`
  notebook or a page, by which package it belongs to — is the `examples`
  skill**; consult it before adding or editing one.
- **An example documents itself, and the documentation never enumerates the
  examples.** The examples travel with the *repository*, not with the wheel or
  the npm package, so a catalog of them inside a book serves a reader who does
  not have them and rots for the one who does. Each example's module docstring
  (or a page's header comment) says what it shows, what it needs and how to run
  it; the books' `examples.md` pages say only where the directories are, how to
  run each family, and at most name one or two entry points. A topic page may
  still point at *one* example that shows what it is explaining — that is a
  cross-reference, not a catalog.
- **The code editor is `crates/clausters-editor`**, a crate of the workspace:
  a Python editor with an interactive session that works with any Python,
  clausters or not, drawn by the GUI host it links -- the application
  (`src/app.rs`) is a client of the host in its process, and asks the
  program it runs in for everything else through a `Platform` trait. The
  same application built for wasm32 is the editor as a page, with a
  JavaScript session on the web client's engine (`page/`, its own npm
  package and build). Its binary is `clausters-editor`, its version the
  workspace's, and its wheel (`wheel/`) is the client's `editor` extra.
  `.github/workflows/clausters-editor.yml` checks what is its alone (the
  session's driver, the notices, the wheel); its Rust is checked with the
  workspace's. **Adding, removing or updating a library it ships -- a crate
  the binary links, an npm package of the page -- regenerates its
  third-party licenses** (`node scripts/notices.mjs` in the crate, in the
  same commit; CI checks it) after checking the new license against its
  GPL -- the rule is in its README, "Third-party licenses".

- **This file is read by every coding agent working on the repository**
  (Claude Code through `CLAUDE.md`, which only imports it; Codex directly).
  Skills live in `.agents/skills/` and hooks in `.agents/hooks/`, one copy
  each; `docs/contributing.md` ("Coding-agent instructions, skills, hooks and
  settings") says how each agent is wired to them. A rule goes here or in a
  skill, never in an agent-specific file, and **each rule has one home**,
  which the others link to rather than restate: this file the standing
  rules, a skill a procedure, `docs/architecture.md` the structure,
  `docs/decisions/` the why. A skill states no history (no milestone, no
  date, no "used to"; that is the plans' and git's) and cites only what
  exists: `crates/clausters-checks/tests/skills.rs` checks both.

- **Either agent can continue and finish the other's work**, without a formal
  handoff or access to its private memory. Before resuming, read the relevant
  plans and inspect the current branch, working-tree diff and staged changes;
  preserve unfinished work and verify what still needs checking. Shared rules
  belong here or in a skill, decisions in `docs/decisions.md`, pending work in
  its plan, and shipped work in git history. Keep those current so continuing
  does not depend on a private conversation. If both agents are active, coordinate
  writes to the same files and serialize staging and commits in this checkout.

## Cross-client build strategy

Multiple clients exist or are planned (Python, the web client in TypeScript,
the GUI host native + browser/wasm). The rule: **finish and polish one reference
client at a time, then port** — never grow two full clients in parallel. What
makes a port cheap is keeping all language-agnostic logic in the shared core
(`clausters-core`/`clausters-ffi`, plus the agnostic `host` traits in
`crates/clausters-gui`) and pushing logic down there **as you write it**, so each client
stays a thin language-specific shell (idiomatic API + concurrency/scheduling).
Porting then = rebind the same core (ctypes/N-API/wasm), not reimplement it.
Full rationale in `clients/python/PLAN.md` ("Build strategy"). Always factor
new work with this modularity in mind.

### Non-divergence: the clients are one client in two languages

**The standing rule, above any milestone's acceptance and any example's
convenience.** Every part of it has been broken at least once, and each clause
is here because of that:

- **Both clients have the same functionality and the same surface.** A verb,
  a class or a figure that exists in one and not the other is a defect, not a
  head start — whichever direction it runs in. "The port has not reached it
  yet" is a reason for a plan entry, never for a surface that stays.
- **Implementation details add nothing.** A binding, a door, a wasm export or
  a convenience wrapper may not grow surface the other client lacks. If some
  language needs a different *shape* for the same capability, that is `idiom`
  and it is written in `docs/bindings.md`; if it needs a different capability,
  it is a gap and is written down as one.
- **The examples add nothing.** An example is written correctly against what
  exists. It never invents a surface, and **the client is never modified to
  satisfy an example** — that is how a scaffold becomes a norm. An example
  that cannot be written with the supported surface is reporting a missing
  feature, and the feature is decided on its own merits, in both clients.
- **An example that exists twice is one example in two languages.** Same
  material, same names, **the same imports from the same modules** and **the
  same calls to the same API in the same order** — not merely the same
  result on screen. Where one client's spelling differs the call is still
  the same call (`Session.page` is the page's
  `Session.live`); where a *platform* makes one line impossible, that line is
  named in the example's own prose and the gap is written into a plan. Two
  programs that produce a similar picture by different calls are a divergence,
  not a port: **when a port lands, put the two side by side and read them
  against each other**, verb by verb, before believing either one.
- **The host is one**, native and browser: the same Rust, compiled twice.
  There is no "web version" of a widget, a renderer or a rule. **A behaviour
  that differs between the two is a defect, always** — never a platform's
  quirk, never something the page "does differently". The same holds for a
  behaviour that differs between the two *clients*: the drawing rules live in
  the host and the mapping rules in the shared crate, so when one client does
  something the other does not, the question is never "what does this client do
  wrong" but **"why are these two programs not the same program"** — and the
  answer is almost always a call the port improvised. Diagnose that before
  diagnosing the symptom.
- **A page has a filesystem.** The engine's file commands run in a Worker
  over the origin private file system (OPFS), so a path in a tab names that
  storage: `/buffer_allocRead`, `/buffer_write`, `Buffer.read` and
  `render({ path })` all read and write it, and under node the same path is
  the disk (`clients/web/src/base/files.ts`; `docs/decisions.md`, "A path in a
  page is its own storage"). So "a page has no filesystem" or "the engine in
  a page has no data directory" is **never a constraint** to design around: a
  data directory in a page is a directory of OPFS. Where something a native
  server keeps on disk is not wired to OPFS in the page yet, that is a gap of
  the port, written down as one -- not a property of the platform.
- **The clients do not draw.** A client names what to look at (`plot`,
  `scope`, a widget in a GuiDef) and the host draws it. Anyone who would
  rather draw their own canvas is writing their own program, and that is
  outside this project — not a surface it provides, documents or keeps in
  step.
- **The logic is in Rust, and there is one of it.** Numeric, timing and
  drawing rules live in `clausters-core` (or in the host, for what only a
  renderer does) and every client binds the same one. Two implementations of
  one rule is how the same data comes to look different in two places, and it
  is never found by a compiler.
- **What is built is adapted, never written again.** A function, a view or
  a behavior the project already has is the one a new place uses: where it
  does not fit, it is extended -- a parameter, a window onto it, a hook --
  and the new place calls it. A second version written beside it, however
  small, is the defect. It holds across applications most of all: a box of
  samples in the multitrack *is* the audio editor's view of its take,
  placed, however different the job it does, so its zoom to the samples,
  its spectral view and its cursors come with that view and are never
  rebuilt; the multitrack keeps only what is its own (where a box is, its
  frame, its fades, its grips). Before writing a picture, a read, a
  transport rule or a gesture, find the one that exists and say in the
  change why it could not be reused if it was not. The `gui-widgets` skill
  says how for views. **A fix is held to this as a feature is**: it goes
  into the owner of the rule that was wrong, and is never a guard, a
  special case or a second path written where the symptom showed; a fix
  that cannot be made there without breaking a principle of
  `docs/architecture.md` is a design error, named as one in its plan
  rather than patched around.
- **A replacement replaces, in the same change.** When something the
  project has is written anew -- an element, a dialog, a rule, a module --
  every caller of the old one moves to the new one and the old one is
  deleted in the commit that lands it. A plan never splits the two, and a
  milestone that builds the new one is not done while the old one still
  has a caller: two implementations of one thing, even for a day, means
  each application shows whichever it happened to call, and the newer
  one is the one nobody sees. *(Written 2026-11-26: the host's
  `file_dialog` element landed beside the applications' file forms, its
  callers left for a later milestone, and every application went on
  drawing the old dialog.)*
- **Before writing, find the owner.** `docs/architecture.md`, "One
  implementation of each thing", holds these rules in working form and a
  table of each concept and the one module that implements it. Read it
  before adding a module, an element, a public function or a script; the
  commit that adds one says which existing one was considered and why it
  was not extended, and a new concept adds its row. A refactoring that
  joins copies keeps behaviour: the suites pass with no test edited, and a
  difference between the copies is settled as a bug fix or a design error
  named as one, in a commit of its own.

### The packages move together

Four packages share every surface worth changing — the **server** (`crates/clausters-server`
and the shared crates beside it), the **Python client**, the **web client**, the **GUI host** — and
each wire has an end in two or more of them. So a change is not finished when
its own package builds: **it closes with a pass over the packages it touches**,
in the same commit. Porting is not a task to schedule later.

**The repository root is a virtual workspace: every component is a crate
under `crates/`**, the server among them (`crates/clausters-server`, the
package `clausters`), and nothing at the root is a package. The server is the
workspace's default member, so `cargo build`, `cargo test` and `cargo run`
with no `-p` act on it alone.

**The GUI host is a crate, `crates/clausters-gui`, and a client of a kind of
its own**: the two language clients (`clients/python`, `clients/web`) drive
it, and it can act alone, as a standalone application over an embedded
server. It is a member of the workspace (one lockfile, one `target/`);
the default member is the server, so the host is built and tested by name
(`cargo test -p clausters-gui`), never through `--workspace` together with
the server's feature rows, since cargo unifies features across what one
invocation builds. What it draws with (the rectangle, the color and size
roles, the triangle batch, the face) is a crate of its own beneath it,
`crates/clausters-gui-draw`, which names nothing of the host.

The wires and where their ends live:

- An **OSC command** (`crates/clausters-server/src/osc`) — its reference in `docs/schemas.md`, its
  builder in `clients/python/clausters`, its builder in `clients/web/src`.
- A **`/gui_*` widget or prop** — the host in `crates/clausters-gui/src`, the reference
  in `docs/gui-protocol.md`, the builders in both clients' `gui` modules.
- A **client API** — the Python client is the reference and the web client
  ports it. If the surface does not exist in TS yet, say so in the commit and
  leave `clients/web/PLAN.md` naming the shape the port must follow, so the two
  do not re-derive it differently.
- A **shared-core function** (`clausters-core`) — every client binds the same
  one; new numeric or timing logic belongs there rather than in a client. Its
  bindings are declared in `docs/bindings.md` and enforced by
  `crates/clausters-checks/tests/bindings.rs` (C ABI ↔ wasm) and
  `clients/python/tests/test_native_parity.py` (C ABI ↔ ctypes): a new symbol
  that reaches only one of them fails a test until the table says why. The
  ctypes types are held against the C ABI's generated header,
  `crates/clausters-ffi/include/clausters_ffi.h`, which
  `crates/clausters-checks/tests/c_header.rs` keeps equal to the crate: a
  change to the C ABI regenerates it in the same commit
  (`CLAUSTERS_BLESS=1 cargo test -p clausters-checks --test c_header`).

**What is actually checked, and what is not.** The compiled Rust is safe:
cargo refuses to build a caller of a signature that moved. Everything else is
on trust, so that is where drift accumulates:

- **Nothing runs any example.** Not the server's `examples/` (mostly Python
  driving the server), not `clients/python/examples/` (including the GUI ones),
  not `clients/web/examples/`. CI runs none of them, and a Python signature
  change breaks them at a call site no build ever reaches. They are the manual
  test surface, so run the ones the change touches, by hand. **After changing
  any Python signature, also run `npx pyright` in `clients/python`** (nothing
  vendors it; npm's cache is the install) — its
  `pyrightconfig.json` turns every rule off but the five that catch exactly
  this (it is a call-site check, not a type check), over the package, the tests
  and both example directories. The modules whose API is settled turn its
  **basic** mode on in their first line (`# pyright: basic`: the modules of
  `clausters.document` and the multitrack's session and views, so far). **`ruff check .`** at the
  root lints every Python file for unused and undefined names and likely
  bugs (`ruff.toml`). CI runs both; the baselines are zero, so anything they
  print is yours; `docs/contributing.md` explains the rule choice.
- **The web package is typechecked against nothing else.** Its Python (the
  parity generators `clients/web/tests/gen-*-vectors.py`) imports the Python
  client; its pages (`clients/web/tests/*.html`, `examples/**`) and its node
  scripts (`examples/**/*.mjs`, which author the example bundles) are plain
  modules no type-checker reads; `npm run lint` (`biome.json`, run by
  `test.sh` and CI) is what reads them for unused and undefined names and
  likely bugs, with a baseline of zero. `./build.sh && ./test.sh` from
  `clients/web` is the only thing that proves the package works — and `dist/` is git-ignored, so build
  before testing, always. Re-run the generators and commit whatever vectors
  move.
- **The pages run in one browser while developing.** `clients/web/test.sh`
  runs its acceptance pages under headless Chrome; `--browsers chrome,firefox`
  runs them in every browser the suite knows, and that pass is **required
  before a release and run on request otherwise** -- never as part of a
  feature's ordinary testing, since it repeats the slowest half of the suite.
- **A test CI runs opens no window.** CI has no display and gets none (no
  `xvfb-run`): a test that has to open a native window -- a plugin editor, a
  host window -- is `#[ignore = "opens a native window; run by hand with
  --ignored"]`, beside a headless test of whatever it can check without one,
  and is run by hand on a display (`cargo test ... -- --ignored`) when the
  code it covers changes.
- **CI does not lint everything.** It skips the def-family feature matrix and
  never builds the docs, so between a push and a tag rustdoc's lints are watched
  by nothing: `.agents/skills/feature-matrix/check.sh`. A release runs the whole
  matrix before it publishes, which catches these — but only once they are
  already on `main`.
- **The staged artifacts go stale silently** — the binaries bundled in the
  Python package (`scripts/refresh-bin.sh`) and the web package's `dist/`.
- **The books drift last and loudest.** A concept renamed in one client is
  renamed in all four books, and a command's reference page changes with the
  command. And the doc build is the one check the compiler cannot help with at
  all: a dangling TSDoc `{@link}`, a page missing from a `SUMMARY.md`, a
  docstring pydoc-markdown chokes on — all of it compiles, tests and lints
  clean, and only CI's `docs` job (minutes after the push, in a job nobody
  watches) says otherwise. **Run `scripts/check-docs.sh` before committing
  anything a book reads** — its own pages, a Python docstring, a TSDoc comment:
  it runs the same four builds CI does, with the same pinned tools, in about
  five seconds. The pre-commit hook runs it for the books the tree touches, but
  it is a convenience, not a gate.

## Language conventions

- Everything under a `src/`, `tests/` or `examples/` directory (code, comments, strings,
  test names) is in English.
- **Git commit messages are in English** (subject and body), ASCII-only.
- **A source file is ASCII, in every language.** Code, comments, doc comments,
  docstrings and the strings an application prints or logs: the aside is `--`,
  never an em dash, and the rest goes the same way -- `...`, `->`, `<->`, `*`
  for a product or a middle dot, `-` for a minus sign, `+/-`, `<=`, `>=`,
  `sqrt()`, `^2`, `_i`, `pi`, `beta`, `sum`, `degrees`. A character a terminal,
  a diff, a grep pattern or an editor's font may not render is a cost the
  reader pays and the prose never repays. `crates/clausters-checks/tests/ascii.rs` enforces it over
  every tracked source, configuration and page file, and **prints the file, the
  line and the codepoint** when one appears.
  - The exception is the file whose *subject* is the character: a glyph table
    keyed by what it draws, a dead-key composition doc, a test over a letter
    that takes two bytes, an example about accented text, a utf8 test vector.
    Those are named one by one, with the reason, in that test's `DATA` list --
    adding a file there is a claim about what it is, not a way past the rule.
    Where the character must reach a screen from otherwise ordinary code, it is
    written as an escape (`\u23FB`) rather than pasted in.
  - **The books are not covered**: `docs/`, the three `docs/src/` trees and the
    `PLAN.md` set are read rendered, where the typography is the point, and
    they keep the em dash. A docstring is *not* a book even though it is
    published into one -- it is read in the editor first.
- The `PLAN.md` roadmaps (`crates/clausters-server/PLAN.md`, `clients/python/PLAN.md`,
  `crates/clausters-gui/PLAN.md`, `clients/web/PLAN.md`), `docs/decisions.md` and the frozen
  `docs/history/build-log.md` are in English. The conversation with the user is
  in Spanish.
- **Prose uses the API's own verbs for API actions.** When the protocol or
  API has a verb for an action, the documentation (books, docstrings,
  comments) names the action with *that* verb: a node or widget is **freed**
  (`/node_free`, `/gui_free`, `node.free()`) — never "destroyed", "deleted" or
  "killed"; a def is **sent** and **loaded**; a server is **booted**; an
  element is **rendered** (never "realized" — see the arrangement vocabulary
  below). Everyday synonyms make the prose drift from the surface the reader
  actually types against.
- **Name the structure, not the category.** "Material" is a category — it can
  be samples, a def, a pattern, a routine — so it never names a thing that has
  a name: a buffer is a **buffer**, its contents are **samples** (data), a
  def is a def, a pattern a pattern. Where the general term is genuinely
  needed, the arrangement already has one (**element**, and a clip's
  **contents**), and the concrete word is still preferred when the code knows
  which it is. The same rule catches "the material" standing in for "the
  multitrack", "the audio" or "whatever is played" — say which. The verb
  goes the same way: **"materialize" names no act** — the change of state is
  **rendered**, memory is **built** or **allocated**, an iterable is **read**,
  a spilled payload is **restored**. Only "materialize an iterable" in its
  plain Python/TS sense survives, and only where nothing is being generated.
- **"Score" names two structures, so the prose says which.** A **symbolic
  score** is notation: staves, notes and their engraving, edited as MEI — the
  `Score` of `clausters_notation` and of both clients' engraver, and the
  score editor's. An **OSC score** is a list of timed OSC bundles that an
  offline render runs — the Python client's `OscScore` and the server's
  render script. The class names stay (`Score` alone is the symbolic one);
  where the context does not settle it, the prose writes "symbolic score" or
  "OSC score", never a bare "score".
- **A metaphor that has to be decoded is not an explanation.** The economic
  register (`cost`, `pay`, `price`, `cheap`) is the project's and stays, but
  the *benefit* side is always a plain verb: something **gives**, **adds**,
  **saves**, **keeps**, **makes legal**, **checks** — never "buys". "Buys a
  catalog with one name", "buys the right to write", "buys checking" say less
  than the verbs they replaced, and "What X buys is …" as a paragraph opener
  is a tic: state the claim. Name the relation itself with the term of art,
  **trade-off**. (`buy` survives only in the `PLAN.md` set, as record.)
- **A rename is not a search-and-replace.** An uncountable word swapped for a
  countable one leaves a hundred sentences ungrammatical ("the samples is",
  "a session's samples lives", "the samples's shape") and a few meaningless
  (a roll's contents are notes, not samples). After any vocabulary change,
  re-read the sentences it touched: agreement, the possessive, and whether the
  new word is the right one *there* — often it is `buffer`, `take`,
  `multitrack`, `contents` or `audio` rather than the one word the rename
  reached for.
- **A word this domain already owns never names a language construct.**
  `rest` is a **silence** here, so it never names varargs or a leftover: an
  event handler's tail is the `payload` (`def on_score(tag, *payload)`,
  `(tag, ...payload) =>`), and a builder's leftover options are `params` or
  `options`. The JavaScript object-rest idiom (`const { flow, ...rest } =
  options`) is the language's own construct and stays. The same care goes to
  every term the notation, arrangement and audio vocabularies have claimed —
  `note`, `voice`, `staff`, `clip`, `take`, `element`, `slot`, `tie`, `step`:
  reusing one for a generic programming thing costs a reader a double take on
  every line it appears in.
- **Type and class names** are CamelCase, with an acronym inside a name
  taking only its first letter in uppercase — `OscFunc`, `MidiFunc`,
  `OscUdpInterface`, `OscTcpInterface`, `NodeIdAllocator` — never all-caps
  (`OSCFunc`, `OscUDPInterface`). This holds both for the Python client (and
  any later class-based client) and for Rust, which already follows it by
  idiomatic style (clippy's `upper_case_acronyms`). The only all-caps
  acronyms left are verbatim external-API symbols, kept as cited: Faust's C
  API FFI in `crates/clausters-server/src/faust` (`UIGlue`, `CsigFConst`, `CboxHSlider`, ...) and, in
  docstrings, sclang's `OSCFunc`/`MIDIFunc`.
- **Naming the components** (in the documentation and in our conversations),
  keep these three distinct — each form, English or Spanish:
  - `clausters-server` / "servidor clausters" / "clausters server" — the
    **Rust server**.
  - `clausters-python` / "clausters python" — the **Python client**.
  - `clausters-cliente` / "clausters cliente" / "clausters client" — **an
    unspecified client** of the clausters server (a protocol consumer in
    general, not the Python one specifically).
- **The three applications, and where the multitrack lives.** The project is
  built around three classic applications over **one document**: the **audio
  editor**, the **multitrack editor** and the **score editor**. The document is
  `crates/clausters-document` and its vocabulary is the field's settled one —
  **source**, **region** (a window onto a source, with its own identity),
  **take lane** (a track's contents, and a track holds several — comping),
  **track**, **automation**, **session**. The GUI host binds that document, which is what
  makes an application programmable from the host and identical from every
  client. The design is in `crates/clausters-document/PLAN.md` ("The turn: the
  arrangement stops being a projection", milestones `O21`-`O24`).
  In prose the layer is *"the multitrack"* / "el multipista" — the type is
  `clausters_document::multitrack::Multitrack` and it holds tracks, take lanes,
  regions and the timeline they sit on, which are the multitrack editor's
  elements and nobody else's *(renamed 2026-09-08; it was `Arrangement`, which
  was `FormEditor`'s word for a layer that no longer exists, and "arrangement"
  is retired as a term of art)*. **The work has no name of its own**: there is
  no structure that is *the piece*, so "the piece" and "the composition" are
  both retired as terms of art *(decided 2026-09-17)* and the prose names the
  structure it means — a `Multitrack`, a `Timeline`, a document, a session, a
  take. A sentence that resists the substitution is a sentence that did not
  know which one it meant. Never the bare "the model" either (it reads as the
  node tree or a def). The verb for a generator becoming material is
  **render**, never "realize"; the *graphic* direction is **draw**.

- **An application's behavior rules are written down, and an addition keeps
  them.** `docs/app-behavior.md` says what a window shares, what bounds a time
  axis, how a stacked view's rows are laid out and what is history; read it
  before changing an application and check the change against its list (two
  windows open, zoom out to the end, the vertical with many channels, the
  behavior the change did not touch). A rule found by fixing a regression is
  added there in the same commit.

- **`clausters.form` is a frozen, secondary module and is not that model.** It is
  a small client-side algebra for placing elements in time (`FormElement`, the five
  primitives, `Aggregate` with its **concrete**/**logical** kinds) with **no
  view** — `FormEditor` was removed on 2026-09-06 along with its examples, its
  tests and the book chapter built on it. It takes no new work and nothing is
  designed around it; `clients/python/docs/src/form.md` is its whole
  documentation and says why — the step-by-step tutorial that taught it as *the*
  way to compose was deleted with it (2026-09-08), and
  `clients/python/docs/src/document.md` is the document's chapter, not
  `form`'s. Do not extend it, do not project a view out of it,
  and do not treat its shape as the arrangement's.

- **A view is configured by what it holds, never by which class built it.** What
  is fundamental is the **data structures** — samples, notes, events, curves,
  segments — and the verbs they admit. A clip, a track, a roll, a waveform are
  **views**, and what a hand may do to a clip (move, trim, split, join) is asked of the
  structure inside it — does it have an addressable time axis — and never of a
  type list. An `isinstance` against an arrangement class deciding whether an
  *edit exists* is the defect, and it is how one action comes to be implemented once
  per type instead of once. The wire already gets this right (a `field` with a
  placement is a clip; nothing on it names an "audio clip" or a "midi clip"),
  and so do the structures an edit produces — a cut yields `Segment`/`Segments`,
  which are general to anything with a time axis and not the arrangement's own.

## Commit workflow

**Work directly on `main`.** This is a single-maintainer repo; commit to
`main` unless the user explicitly asks for a branch or a PR. Do **not** create
a feature branch on your own — this overrides the default "if on the default
branch, branch first" behavior.

**Commit message layout:** use a one-line subject of at most 72 characters,
a blank line, then a body explaining what changed, why and the relevant
validation. Wrap body paragraphs at 72 columns with actual newline characters;
do not put a whole paragraph on one physical line or write literal `\n`
escapes. Separate paragraphs with a blank line. Before committing, check the
exact message file for ASCII, line lengths and trailers, and pass it with
`git commit --file` so shell quoting cannot change its layout.

**No trailers in commit messages.** Not `Co-Authored-By:`, not a "generated
with" line, not attribution of any kind, whoever or whatever wrote the commit.
The subject and body are the entire message, and the last line is prose. The
history records *what shipped and why*; how it was typed is not part of that
record. The same holds for a PR description.

Before generating any commit that touches Rust, run `cargo fmt` (or at least
`cargo fmt --check`) and include the formatting fixes — the tree must be
`cargo fmt --check`-clean. Do not hand-format Rust against rustfmt; rustfmt is
the source of truth. (Likewise keep the build green: the core must compile and
test with any combination of the def-family features `synth`/`faust` — both,
either alone, or neither — and without the `embed` feature.)

**Clippy must come back clean, always — zero warnings, not "no new ones".**
Run `cargo clippy --all-targets` before committing Rust and fix whatever it
reports, **including warnings the commit did not introduce**. A warning that is
genuinely wrong gets a scoped `#[allow(...)]` **with a comment saying why** —
never a silent pass.

Why this is a standing rule rather than a one-off cleanup: left alone,
warnings compound. One stale warning becomes background noise, the next hides
behind it, and the output stops being read.

**The toolchain is pinned** in `rust-toolchain.toml`, for every build under
the repository root and for CI, which installs what the file says. A new rustc
release therefore cannot turn a green tree red with no code change: a new
lint, or an existing one widened, arrives as the commit that raises the pin.
The weekly `stable` job of `.github/workflows/audit.yml` runs fmt, clippy and
the tests against the newest stable, and **when it goes red the pin is
raised**: edit the channel, fix what the new compiler reports (warnings on code
nobody touched are normal there, and are that commit's to clear), and commit
the two together. Never leave the job red, and never raise the pin inside a
feature's commit.

Clearing warnings that predate the work at hand goes in its **own commit**,
separate from the feature, so the feature's diff stays readable.

Note CI lints `--workspace --all-targets` and the GUI crate, but **not** the
def-family feature matrix — a warning that only appears under
`--no-default-features` (or under one family alone) will not be caught there —
and it never builds the **docs** at all, so rustdoc's own lints (a `[`link`]`
to an item that was renamed, moved or made private) are caught nowhere but
here. Run the matrix locally when the change touches feature-gated code or doc
comments: `.agents/skills/feature-matrix/check.sh` runs all of it in one go, and
the `feature-matrix` skill lists every command it covers.

The doc build walks the def families for the same reason clippy does, which
settles how a doc comment names something across a feature seam: **in
backticks, not as a link** (`dsp::denormals` naming `server::backend`,
`server::defstore` naming `faust::cache::FaustRecord`) — a link there resolves
only in the build where the target is compiled in.

## Versioning

Three version numbers answer different questions and must stay distinct: the
package SemVer (`Cargo.toml`, the wheel), and the two binary ABI counters
`ABI_VERSION` (embed/IPC) and `CORE_ABI_VERSION` (core FFI), which are the source
of truth for binary compatibility. The release rules — the pre-1.0 breaking tier,
when each counter moves, the one-way linkage between them — are in the
`release-versioning` skill; the rationale is in `docs/decisions.md`.

## Testing via the Python launcher: refresh the bundled binaries first

The client launches its native artifacts with precedence **env override →
bundled copy inside the package (`_bin/`, `_libs/`) → workspace `target/`**,
so the bundled copy wins and goes stale the moment a crate is rebuilt: a
manual test can silently exercise pre-change binaries. Before any manual or
visual test launched through Python, check how the client is installed and
refresh what it launches, or point the overrides at the workspace build; the
procedure is the `clausters-python` skill, "Testing through the launcher".

## E2E testing rule

The Bash sandbox isolates the network between invocations: a server started in
one invocation is unreachable from the next, and UDP packets to localhost are
silently lost. Always run server and client in the **same** Bash invocation
(server in background with `&`, then the client, then kill), e.g.:

```sh
(./target/debug/clausters & PID=$!; sleep 1.5; \
 ./target/debug/examples/osc_ping status vibrato quit; kill $PID 2>/dev/null)
```

## OSC decoding

All incoming OSC bytes, on the server and in every client, decode through
`clausters_core::wire::osc::decode_packet`, the one door (`docs/architecture.md`,
"One implementation of each thing"), so decoding and any hardening stay in one
place.

## The def-family features: `synth` and `faust`, both default

The two def families are independent Cargo features, and **both are on by
default**: `synth` (SynthDef/UGen graphs, `/def_send synth`) and `faust` (FaustDefs,
`/def_send faust`). They are **peers** — never treat one as the fallback of the other,
in code or in docs. They combine freely; a custom build can ship either alone
(see `BUILD.md` for the matrix). The node tree only sees `dyn SynthNode`, which
keeps the families symmetrical — feature-gate new work accordingly.

## The `faust` feature and libfaust

Because `faust` is default, a plain `cargo build` / `cargo test` needs libfaust
built **with the LLVM backend**, from source under `~/.local` (`BUILD.md`,
"Building libfaust from source"; `build.rs` looks in `FAUST_PREFIX`, then
`~/.local`, then `/usr/local`). The core must still **build and test without
the feature and without libfaust installed** (`--no-default-features`); keep
that path green. The artifacts carry a `DT_RPATH`, never a `RUNPATH`, so that
an installed package finds the libfaust it bundles (`BUILD.md`, "Relocatable
artifacts"; `docs/decisions/faust.md`).

Every libfaust call that touches its global state (a compile, an instance made
or freed, a factory freed) goes through `faust::ffi_lock()`, so the faust
suites run in the ordinary parallel harness. A SIGSEGV in a `faust_*` suite
means an FFI path skipped the lock: look there first (`docs/architecture.md`,
the Faust compiler thread; the `faust-embedding` skill).

## Deleting what a reader has (non-negotiable)

A reader's files are theirs and some have no other copy. A dialog once deleted
the folder it showed for the entry selected, and scripts removed folders they
had only written in.

- **A file or a folder of a reader's goes to the desktop's trash, through
  `host::trash::to_trash`, and nowhere else.** Never `std::fs::remove_*`, a
  shell's `rm` or a platform's call made beside it. **There is no delete for
  good to fall back to**: what cannot go to the trash stays where it is and
  the reader is told why, on every platform.
- **A delete acts on the entry selected, or on nothing**: never on the folder
  shown, a default or a path rebuilt from parts. An alert dialog asks first,
  names the entry, says what becomes of it and has Cancel as its default.
- **The dialogs that open and save delete nothing on the disk**
  (`docs/app-behavior.md`).
- **A program removes only what it made**, by the exact names it gave, and a
  folder whole only when it made the folder itself: never one a reader named
  (a data folder, a prefix, an output path), nor what matches a pattern wider
  than its own names. In a script, a path that goes to `rm -r` cannot be
  empty. `crates/clausters-checks/tests/deletes.rs` lists every file that
  deletes with what it deletes: a new row is a claim that no reader's file is
  among it, checked before it is written.
- **A test deletes in a folder it made**, with the trash and the home it uses
  set to folders of its own where the code reads them from the environment,
  and is read for what it would reach on the machine before it is run.
- **A port to a platform starts here.** The platforms differ in what they do
  with no trash, and the shells' defaults delete for good. A platform is not
  supported until `crates/clausters-gui/tests/trash_by_hand.rs` has run on it,
  against a disk with a trash and against each kind it has without one (a
  network drive, a removable one, a Recycle Bin turned off, an item larger
  than its bin). An unknown platform refuses.

## RT-safety (non-negotiable)

The audio thread (`Engine::process_block` and everything it calls) must never
allocate, free, lock or do I/O. Commands arrive fully pre-built over a
lock-free FIFO; freed memory leaves through the garbage FIFO and is dropped on
the network thread. `crates/clausters-server/tests/rt_safety.rs` guards this with `assert_no_alloc`.

Denormals: every processing thread runs in flush-to-zero mode —
`dsp::denormals::flush_to_zero()` is re-armed in the cpal callback and armed
in `render()` (both, so NRT stays sample-identical to RT) — and Faust
factories are compiled with `-ftz 2`. Keep all three call sites if you touch
them; `crates/clausters-server/tests/denormals.rs` and the Faust tail test in `crates/clausters-server/tests/offline/golden.rs` guard
this. The one exception: the Faust *compiler* path runs inside
`dsp::denormals::normal_precision` (libfaust's interval typing aborts under
FTZ/DAZ; the guard restores the armed mode on exit) — keep that bracket too.
