# Contributing

Working on Clausters itself. The internals — threads, memory lifecycle, invariants, how to add a UGen — are in [Architecture](architecture.md); this chapter is the practical setup around it.

## Build and test

```sh
cargo build                 # core, no audio device needed to compile
cargo test                  # the full core suite
cargo clippy --all-targets  # lints (kept clean)
cargo doc --no-deps         # the API reference
```

The core **must always build and test without any feature and without libfaust installed**, and with any combination of the def-family features `synth`/`faust` (both, either alone, or neither — most integration suites are gated on `synth`, so the featureless run is thin by design).

The GUI host is a member of the workspace with a feature set of its own. The workspace's default member is the server, so the host is built and tested by name (`cargo test -p clausters-gui`) or from inside `crates/clausters-gui`, and it carries the same rule: it must build with any combination of its optional families (`notation`, `patcher`), with and without `midi`, `font-atlas` and `standalone`. `crates/clausters-gui/check-features.sh` runs that matrix — clippy, rustdoc, the wasm gate and the suite over each configuration — and is the sibling of the def-family matrix below.

## System build dependencies (Ubuntu 26.04)

```sh
# default build (PipeWire audio + ALSA-seq MIDI)
sudo apt install build-essential pkg-config libasound2-dev libpipewire-0.3-dev libdbus-1-dev clang
# only for the matching optional feature:
sudo apt install libjack-jackd2-dev          # --features midi-jack
# plain-ALSA build (no PipeWire libs):
#   cargo build --no-default-features --features synth,realtime,midi
```

`pipewire` is a default feature (the target systems always ship PipeWire), so
the default binary hard-links `libpipewire` and expects it at runtime. `clang`
is only used at build time by bindgen (it parses the PipeWire C headers to
generate bindings); the toolchain itself stays `rustc` + `gcc`. `libdbus-1-dev`
is there for `rtprio`, also a default feature: cpal promotes the audio callback
thread to `SCHED_FIFO` through RTKit over DBus. The `midi-jack`
build links against jackd2's `libjack` but resolves to PipeWire's `libjack`
under `pw-jack` at runtime.

## The `faust` feature (default)

The FaustDef family is **on by default**, so a plain `cargo build` / `cargo test` needs **libfaust built with the LLVM backend** on the machine. Distro packages (e.g. Ubuntu's `libfaust2t64`) ship without it and without headers, so it is built from source and installed under `~/.local`, once. The reproducible recipe is in `BUILD.md` (the "Building libfaust from source" section). `build.rs` locates the library through `FAUST_PREFIX`, falling back to `~/.local`, then `/usr/local`.

```sh
FAUST_PREFIX=~/.local cargo test           # the prefix is only needed if it is not ~/.local
cargo test --no-default-features --features synth,realtime   # no libfaust needed
```

Every compilation FFI call goes through `faust::compiler::ffi_lock()`, which serializes libfaust within the process (instantiating from an already-compiled factory is concurrency-safe). That lock is what lets the Faust suites run in the ordinary parallel test harness; a SIGSEGV in a `faust_*` suite is the signature of an FFI path that skipped it.

`build.rs` also writes a `DT_RPATH` of `$ORIGIN`, `$ORIGIN/../_libs` and the build prefix, so the artifacts are relocatable and a distribution can bundle libfaust beside them (which is exactly what the Python wheel does — see `clients/python/build_native.py`). `DT_RPATH` rather than `DT_RUNPATH`: only the former is inherited by transitive dependencies, and it is libfaust, not our binary, that has to find the libz and libzstd its LLVM reaches.

## Real-time safety (non-negotiable)

`Engine::process_block` and everything it calls must **never allocate, free, lock or do I/O**. Commands arrive fully pre-built over a lock-free FIFO; freed memory leaves through the garbage FIFO and is dropped on the network thread. `crates/clausters-server/tests/rt_safety.rs` guards this with `assert_no_alloc` — run it after touching anything on the audio path. Denormals are flushed to zero on every processing thread (`dsp::denormals::flush_to_zero()` plus `-ftz 2` for Faust); see the RT-safety notes in [Architecture](architecture.md).

## End-to-end testing in a sandboxed shell

Some CI/sandbox environments isolate the network **between** shell invocations: a server started in one invocation is unreachable from the next, and UDP packets to localhost are silently lost. Always run the server and client in the **same** invocation — server in the background with `&`, then the client, then kill it:

```sh
(./target/debug/clausters & PID=$!; sleep 1.5; \
 ./target/debug/examples/osc_ping status quit; kill $PID 2>/dev/null)
```

## Running every example

An example runs in two ways: by hand, a cell at a time, and whole. Run whole it
is a test of everything it calls, so two commands run them all, with nothing
seen and nothing heard, and fail on the first that raises an error, prints one
from a thread, or does not end:

```sh
.venv/bin/python scripts/run-examples.py --jobs 6          # clients/python/examples, and the server's Python ones
.venv/bin/python scripts/run-examples.py views/ server/   # the ones with this in their path
cd clients/web && node tools/run-examples.mjs --jobs 4     # clients/web/examples, in headless Chrome
node tools/check-examples.mjs                              # the pages' scripts, type-checked
```

Each Python example has a home, a configuration and ports of its own, so
several run at once. What an example logged, and the pictures of its windows,
are in `target/examples/` and in its tree's `out/look/`. The pages are checked
against the package's declarations as well, since a page's script is read by no
compiler: an argument a function does not take passes in silence there. Like the
launcher, both run the binaries that are staged, so refresh them first
(`scripts/refresh-bin.sh`, `./build.sh`).

## Looking at a window with nobody at the screen

The examples are the manual test surface, and a window can be looked at
without a person in front of it. `scripts/look.py` runs a Python example
against a GUI host that shows no window — each one is drawn offscreen, so it
works while somebody uses the machine and on one with no display — takes the
steps it is given, and leaves a picture of every open window after each one in
the example tree's `out/look/<example>/`:

```sh
scripts/refresh-bin.sh                       # the binaries an example launches
.venv/bin/python scripts/look.py \
    clients/python/examples/editors/patch.py render 0.5 stop
```

A step is a function the example defines, called with no arguments, or a
number of seconds to wait. The example runs its interactive branch, the one a
notebook takes, so the functions its cells offer are the steps. What drives it
is the protocol any script can use: `/gui_capture` writes a window's picture
(`editor.capture(path)`), `/gui_pointer` plays a press, a move or a release to
it (`editor.drag(start, end)`), `/gui_keypress` and `/gui_text` press a key or
type a text into it (`editor.press_key("z", "ctrl")`,
`editor.type_text("name")`), and a host started with `--headless` draws its
windows offscreen on any adapter, a software one included.

One picture is also kept and compared: `crates/clausters-gui/tests/references/window.png`
is a small window of text, a slider and a roll's notes, and a test draws the
same window offscreen and fails when a pixel moved more than two levels in a
channel — the measured distance between a card and a software adapter, so it
holds on any machine that has one (`docs/decisions.md`, "A capture is the same
picture on any adapter"). A change that is meant to move it writes it again
with `CLAUSTERS_GUI_BLESS=1 cargo test --lib -- reference_picture` in
`crates/clausters-gui`; look at the new picture before committing it. Where no adapter
answers the test says so and passes.

## OSC decoding

All incoming OSC bytes decode through `osc::decode_packet`, the single entry point (every transport funnels through it). It is a thin wrapper over `rosc::decoder::decode_udp` — keep that one door so decoding and any future hardening stay in one place.

## Fuzzing the network edge

Because every transport funnels through that one door, one fuzz target covers
the whole inbound parse surface. The harness lives in `audit/fuzz/`, with the
rest of the audit tooling (`audit/README.md`): a cargo-fuzz crate, deliberately
**not** a workspace member, since it needs nightly and only builds through
cargo-fuzz. Run it from that directory:

```sh
rustup toolchain install nightly --profile minimal
cargo install cargo-fuzz
cd audit/fuzz
cargo +nightly fuzz run decode_packet corpus/decode_packet seeds/decode_packet -- -max_total_time=300
```

`seeds/` holds a few versioned valid packets (message, args, blob, bundle) to
start coverage from; the growing corpus and any crash artifacts land in
`corpus/` and `artifacts/` (both git-ignored). Arbitrary bytes must decode to
`Ok` or `Err` — a panic, hang or memory blow-up is a bug; minimize it with
`cargo +nightly fuzz tmin` and fix it (or report it upstream to `rosc`) before
release. Run a few minutes of fuzzing before publishing a release that touched
the OSC path.

## Continuous integration

GitHub Actions runs the same checks this page asks for by hand
(`.github/workflows/ci.yml`), and a job's checks are the repository's own
scripts, never commands written out in a workflow: `scripts/gate.sh` (one
command per gate), `scripts/check-wasm.sh` and `scripts/check-docs.sh`. So a
red job is reproducible with the same line, and a commit meets locally the
gate it meets there. Every job builds with the toolchain
`rust-toolchain.toml` pins, the same one `cargo` uses on a developer's
machine: the `.github/actions/rust` composite installs what the file says, so
no workflow names a version, a component or a target. The newest stable is
tried weekly by the `stable` job of `.github/workflows/audit.yml`; when it
goes red, the pin is raised and whatever the new compiler reports is fixed in
that same commit:

- **lint** — `scripts/gate.sh lint`: `cargo fmt --check` and `cargo clippy
  --workspace --all-targets -- -D warnings` over the workspace, then once more
  for `crates/clausters-gui` alone (`-p clausters-gui`, so it also lints with
  only the features its own manifest asks for), and
  `crates/clausters-apps/check-features.sh`. The tree is clippy-clean; keep it
  that way.
- **test** — `scripts/gate.sh test ROW`, `cargo test --workspace` across the
  def-family feature matrix: `no-features`, `synth-only`, `default` and
  `embed` (default plus `embed`).
- **plugin-host** — `scripts/gate.sh plugins HOST SERVER`: native Rust
  shared-plane, helper and server tests on Linux.
  Prepare checksum-pinned external test sources first; the project-owned CLAP
  fixtures live under `crates/clausters-plugin-host/tests/fixtures`.
  CI runs CLAP alone, VST3 alone and both adapters. The release gate also
  runs their combined functional suite.
  The repository file `third_party/BUILD-PLUGINS.md` describes preparation
  and the local test commands.
- **gui** — `scripts/gate.sh gui` (the host's tests, with its engraver, and
  the code editor's) plus the wasm build gate, `scripts/check-wasm.sh`: the
  engine, the shared core's codec, the NRT worker and the GUI host, every
  bundle `clients/web/build.sh` stages, so the web package's build is proved
  here rather than in the release workflow.
  The `cargo test` and the host gate run with the crate's **default**
  features, which is the whole of what CI knows about it: the host's own
  feature matrix (a family compiled out, `font-atlas`, `standalone`) is
  covered by `crates/clausters-gui/check-features.sh` and by nothing else — run it
  before committing anything feature-gated there, the way the def-family
  matrix is run for the server.
- **python** — `python clients/python/build_native.py --debug`, then `pytest`
  in `clients/python`. pytest is the client's one development dependency,
  declared as the `dev` group in its `pyproject.toml`
  (`pip install --group ./clients/python/pyproject.toml:dev`); the package
  itself has none. On Linux the staging step also needs **patchelf**.
- **docs** — `scripts/check-docs.sh`: the mdBooks and their code
  blocks, with the same mdBook version Read the Docs uses, each with its own generated API pages: pydoc-markdown for the Python
  client book, TypeDoc for the web client book, and none for the editor's
  manual, which is plain Markdown. Each is built the way its own
  Read the Docs project builds it, so a book that breaks there breaks here
  first.
- **bench** — the cost gate, on pull requests only: it builds and benches the
  merge base and then this branch **in the same job on the same runner**, and
  `scripts/bench-gate.py` compares those two numbers. An absolute threshold
  against a committed number cannot work here (a shared runner swings 10-20%
  between runs of identical code), but the ratio of two runs that shared the
  machine can. A failure is measured again before it fails the run: one more
  run of each build, each side keeping its best reading of every row, since
  one pair of runs on today's runners fails on code that did not change.
  Reproduce it locally with two runs of
  `cargo run --release --example bench -- --json` and the same script. A change
  that knowingly trades speed for something else says `[no-bench]` in its head
  commit message and the gate steps aside.
- **audit** — a workflow of its own (`audit.yml`): `cargo audit --file` over
  the workspace's one `Cargo.lock`, and `npm audit --omit=dev` in
  `clients/web`. It runs weekly as well as on any change to a lockfile, since
  an advisory is published against code nobody touched. Only a vulnerability
  fails it — unmaintained, unsound and yanked crates are printed and pass —
  and devDependencies are left out because they are not what a user installs.
  The fix is usually a semver-compatible `cargo update -p <crate>`; run the
  same command locally (`cargo install --locked cargo-audit`) to check before
  pushing. The Python client has no runtime dependencies; clausters-editor
  audits its own lockfiles in its own workflow.
- **platforms** — a workflow of its own (`platforms.yml`) that runs only when
  asked (`gh workflow run platforms.yml`), on the systems and processors the
  project is not developed on: `scripts/check-trash.sh` on Windows and macOS,
  which a platform passes before anything there deletes a file, and
  `scripts/gate.sh workers` on ARM, macOS and Windows, the DSP workers' suite
  many times over and then what waking them takes, printed and not judged. A
  port adds its checks there, each a script of the repository.
- **example pairs** — a step of the `python` job: `scripts/audit-example-pairs.py`, which
  reads a Python example and its page twin and compares the **ordered sequence
  of calls** each makes on the client surface. The non-divergence rule says the
  two are one example in two languages; this is the only thing that checks it,
  and every divergence found before it existed was found by accident. What is
  left over after the case conventions are reconciled is declared in
  `docs/example-parity.md` — the pair table, the idiom table and, per pair, what
  one side says alone. The baseline is zero, so anything it prints is a
  difference nobody declared. Run it after touching either example directory.
- **python lint** — a step of the `python` job: `ruff check .` from the root,
  configured by `ruff.toml` there, over every Python file of the repository
  but the editor application's (which has a workflow of its own). Two rule
  sets, the ones that catch a bug rather than a style: unused and undefined
  names (`F`) and the bugbear set (`B`), less `zip()` without `strict=`, whose
  answer changes what a call does and so is a decision per site. A finding is
  fixed or carries a `noqa` with its reason. CI installs the version it is
  pinned at (`pip install ruff==...`); locally `uvx ruff@<that version>`
  needs no install either.
- **web lint** — a step of the `web` job: `npm run lint` in `clients/web`,
  configured by `biome.json` there, over the sources, the tests, the pages and
  the node scripts (`docs/decisions.md`, "The web client lints with Biome, a
  linter that is one package"). The same two kinds of rule as the Python
  side's, and a `biome-ignore` carries its reason on the line.
- **python types** — a step of the `python` job: `pyright` in
  `clients/python`, configured by `pyrightconfig.json` there, at the version
  the job pins. Nothing in the repo vendors it, so **run it
  with `npx pyright`** from `clients/python` — npm's own cache is the install,
  no global package and nothing to add to a manifest. (The PyPI `pyright`
  package works too and is what a Python-only setup would reach for, but it is
  a wrapper that fetches the same npm build, so keeping both means two versions
  of one tool against a baseline that is supposed to be zero — pick one.)
  It is deliberately **not a type check**. Every
  rule is off except the five that catch a **signature that moved out from
  under a caller** — `reportAttributeAccessIssue`, `reportCallIssue`,
  `reportIndexIssue`, `reportMissingImports`, `reportUndefinedVariable` —
  because that is the one defect class nothing else here catches: the
  examples are the manual test surface and nothing runs them, so a renamed
  parameter, a method that stopped being a `@classmethod` or an attribute a
  class no longer has breaks them at a call site no build reaches. The
  attribute rule reads what a call answers, so a verb that answers one of
  several kinds by what it is given says which in overloads (`play`,
  `render`, `as_def`, the patterns a decorator builds), and a class composed
  into another declares what it uses of it.
  The scope is what those call sites are: the package, the tests, and **both**
  example directories, the Python client's and the server's. The rules left off are not oversights —
  `reportArgumentType` alone reports hundreds of hits on the def DSL (a
  `SynthExpr` where a `float` is declared, which is what operator overloading
  looks like to a checker) and has never caught one of these. The baseline is
  zero; a suppression carries a comment saying why (a cell that redefines what
  an earlier cell used, a call whose `TypeError` *is* the assertion).
  **A module whose API has settled is typed** on top of that: its first line
  is `# pyright: basic`, which turns pyright's basic rule set on for that file
  alone, so the typing grows a module at a time and never asks for a module
  in the middle of a rewrite. The modules of `clausters.document` and the
  multitrack's session and views are the first.
- **faust** — the default `cargo test` covers it, with libfaust built from
  source at the commit pinned in the workflow (the recipe in
  `third_party/BUILD-FAUST.md`) and cached; a cache hit makes the job cheap.
  Upgrading libfaust = bumping `FAUST_SHA` there after verifying locally. The
  featureless / SynthDef-only runs (`--no-default-features`) are what keep the
  build green on a machine with no libfaust.

## Releases and publishing

- **One version, one tag.** The crate, the Python wheel and the npm package are
  a single release carrying the repository's SemVer, so they are cut together
  by one `v*` tag rather than each on its own schedule; `clients/web`'s package
  checker refuses a `package.json` that disagrees with the crate, and the
  wheel's `pyproject.toml` is held to the same number by hand. The binary ABI
  counters are *not* SemVer and move
  independently — the rules, including which of them forces a breaking-tier
  bump, are in the repo-root `AGENTS.md`.
- **Tagged releases** (`.github/workflows/release.yml`): pushing a `v*` tag
  builds the self-contained Python wheel (client + embedded server +
  standalone server binary + the GUI host as a standalone application; Linux
  x86_64 for now) and a server-binary tarball,
  publishes the wheel to PyPI and the web client to npm, and attaches the wheel
  and the binary to a GitHub release. PyPI auth is
  [Trusted Publishing](https://docs.pypi.org/trusted-publishers/) (OIDC — no
  stored token): the PyPI project must list this repository with workflow
  `release.yml` and environment `pypi` as a trusted publisher, and the
  repository needs a `pypi` environment. There is deliberately **no sdist**:
  the package compiles cdylibs from the Rust workspace, which an sdist of
  `clients/python` would not contain. The wheel carries the client's book as
  Markdown, so its build needs `pydoc-markdown` for the API pages.
- **clausters-editor rides the same tag and the same version.** The `v*` tag
  also builds the editor's wheel (on the client's own Ubuntu, the oldest whose
  PipeWire it can link; libverovio staged in it) and uploads it after the client's; the
  editor is a crate of the workspace and takes its version, so every release
  publishes it, and a repeated run skips the version PyPI already has. Its PyPI project, `clausters-editor`, needs the same
  trusted publisher as `clausters` (workflow `release.yml`, environment
  `pypi`); before its first upload that is a *pending* publisher, set up on
  PyPI under the project's name.
- **The web pages run in every browser before a release, by hand.**
  `clients/web/test.sh` runs its acceptance pages under headless Chrome alone
  -- they are the slow half of the suite, and a feature is tested many times a
  day -- and `--browsers chrome,firefox` runs them once per browser. Browsers
  disagree about what an API *refuses*, so a page wrong everywhere passes
  whenever Chrome is the lenient one; the multi-browser pass is required
  before tagging (the `release-versioning` skill's procedure) and run on
  request otherwise.
- **Nothing publishes before the tag is verified.** The `verify` job runs the
  fmt + clippy + rustdoc feature matrix (`.agents/skills/feature-matrix/check.sh`
  — nine of its fourteen configurations are covered by no other automation) and
  `cargo test` on the default set and on `+embed`, against the exact commit the
  tag points at; every other job hangs off it. A tag is not a proof: it can sit
  on a commit whose CI is red or never ran. **Rehearse it without a tag** with
  *Actions → Release → Run workflow* (or `gh workflow run release.yml`): the
  manual trigger runs `verify` and both builds — the wheel and the npm tarball,
  each uploaded as an artifact — and skips both registry legs and the release
  page, so the gate and the packaging are exercised without a one-way publish.
- **The npm leg** builds what CI never does: the `build-web` job installs the
  wasm32 target and the `wasm-bindgen` CLI the lockfiles pin, builds the
  vendored Faust compiler and engraver, runs `clients/web/build.sh` to compile
  and stage the three wasm bundles, passes `npm run check-package` (which
  refuses a `dist/` missing a bundle, or a version disagreeing with the
  crate's) and packs the tarball; `publish-npm` stages that tarball and
  builds nothing, and `npm-approved` waits until a maintainer approves it
  (npmjs.com's Staged Packages, or `npm stage approve`, under two-factor
  authentication) before PyPI and the release page go out. Auth is npm's
  trusted publishing (OIDC) from the `npm` environment, allowed to stage
  only, so no token is stored; provenance comes with it. The procedure and
  the local rehearsal are in `clients/web/BUILD.md`, "Publishing".
- **Read the Docs** hosts each book as a project of its own, all pointing at the same
  repository, each selecting its config under *Settings → Advanced → Path to
  configuration file*: the server/workspace book uses the repo-root
  `.readthedocs.yaml`, the Python client book
  `clients/python/.readthedocs.yaml`, the web client book
  `clients/web/.readthedocs.yaml`, and the editor's manual
  `crates/clausters-editor/.readthedocs.yaml`.

## Conventions

- **Language**: everything under `src/`, `tests/` and `examples/` (code, comments, strings, test names) is in **English**, as are the roadmap files `crates/clausters-server/PLAN.md` / `clients/python/PLAN.md` and the design record `docs/decisions.md`; this book and the rustdoc are the English documentation.
- **ASCII in source**: code, comments, doc comments, docstrings and the strings the application prints are plain ASCII in every language — the aside is `--`, and the rest is spelled out too (`...`, `->`, `*`, `-`, `+/-`, `<=`, `sqrt()`, `^2`, `pi`, `degrees`). `crates/clausters-checks/tests/ascii.rs` checks every tracked source, configuration and page file and names the file, line and codepoint of anything left. A file whose *subject* is the character — the font's glyph table, the dead-key composition docs, the accent tests, a utf8 test vector — is listed with its reason in that test's `DATA`; a glyph that must reach the screen from ordinary code is written as an escape (`\u23FB`). **The books are not covered**: they are read rendered, so this page keeps its em dashes.
- **API verbs in prose**: when the protocol or API has a verb for an action, the documentation names the action with that verb — a node or widget is **freed** (`/node_free`, `/gui_free`), never "destroyed" or "deleted"; a def is **sent**/**loaded**; a server is **booted**. Everyday synonyms make the prose drift from the surface the reader actually types against.
- **Closing a milestone** means, where applicable: code plus tests, a clear **commit message** (that is the record of *what* shipped — there is no separate per-milestone log), the `PLAN.md` roadmap checkbox updated, developer/user docs where the feature touches them (`docs/architecture.md`, `docs/schemas.md`, module docs), and a commented `examples/` entry for user-facing features — the examples are also the manual-test surface, so new human-audible/visual behavior is checked by running one. Add a short entry to `docs/decisions.md` **only** when a choice has non-obvious context — not a per-milestone obligation.

## Project skills

Domain knowledge lives in `.agents/skills/`: `realtime-audio` (RT thread rules, lock-free patterns, cpal), `scsynth-osc` (the OSC protocol and node-tree model), `ugen-dsp` (UGen DSP algorithms), `audio-testing` (testing audio without ears: NRT, golden files, signal asserts, no-alloc), `faust-embedding` (the libfaust C API and lifecycles), and `faust-language` (writing Faust and transposing it to the Signal/Box APIs — sample-level feedback, physical modeling). Process skills: `clausters-python` (idiomatic client use), `clausters-gui` (the GUI host and GuiDefs, and checking it by script), `gui-widgets` (what one graphical element is: its algorithm, size, data source and edit payload), `gui-apps` (how an application is composed of modular components, who owns its state and history, and the process for building and checking one), `performance` (programming for performance: nothing drawn, read or called more than once or beyond what is seen, nothing at rest, and counting that work in a test), `documentation` (how to write and place docs — the Diataxis split, the generated API references, and the dev/decision docs), `examples` (which of the three example directories one belongs to and the form it takes there), `app-exploration` (finding an application's faults as a user would: AI agents at a headless window with a task, others that try to disprove what they report, and random editing held against invariants, with the scripts that run them) and `release-versioning` (the package version, the two ABI counters, and cutting a release).

One skill is a workflow rather than knowledge: `feature-matrix` runs the fmt + clippy configurations of the commit workflow, including the three the CI never builds (`--no-default-features`, and each def family alone). Run it whenever a change touches feature-gated code.

Its counterpart for the documentation is `scripts/check-docs.sh`, which builds the books exactly as CI's `docs` job does. Run it whenever a change touches a book's pages, a Python docstring or a TSDoc comment.

## The commit hook

`.githooks/pre-commit` stops a commit whose `cargo fmt --check` or `cargo clippy` is dirty, for the default feature set of the workspaces the working tree touches (root, `audit/fuzz` and `clausters-editor` are three separate workspaces; the GUI host is a member of the root one), and a commit whose changes break a **book** — it runs `scripts/check-docs.sh` for the books whose sources the tree touches (a book's own pages, and whatever its API generator parses: the Python package's docstrings, the web package's TypeScript). A commit that touches neither costs nothing.

The books are in the hook because they are the check with the least coverage anywhere else: a dangling TSDoc `{@link}`, a page missing from a `SUMMARY.md` or a docstring pydoc-markdown chokes on compiles fine, tests fine, lints fine, and is seen by nothing until CI's `docs` job — which is where most of this repository's red builds have come from. The script builds all four the way CI and Read the Docs build them, with the same pinned tools, in about five seconds; run it by hand (`scripts/check-docs.sh [server|python|web|editor]`) whenever the hook is not in play.

It is versioned in the repo but git only looks at it once you point git at it, so **enable it once per clone**:

```sh
git config core.hooksPath .githooks
```

**It does not enforce anything, and cannot.** `git commit --no-verify` skips it without running it; so does unsetting `core.hooksPath`, or editing the file, which sits in the working tree of the person it is checking. A client-side hook is a convenience, never a gate. What it saves is time: the same failure in two seconds instead of five minutes into a CI run. **CI is the gate** — it runs fmt, clippy, the test matrix and the Python suite, and the person committing cannot skip it. So `--no-verify` is not a licence to land a warning; it just moves the discovery to CI, and the rule in AGENTS.md ("zero warnings, always") is unchanged either way.

A *git* hook rather than an editor's or an agent's, because git is the one thing that knows with certainty that a commit is happening: anything upstream has to guess it from the text of a command line, and a guess that errs permissive is a check that silently is not there. It also covers every commit — from any terminal, editor or script.

It checks the **working tree**, not the index: cargo reads the filesystem, so the tree is what gets linted either way, and the rule in AGENTS.md is about the tree. A dirty experiment left beside a clean staged change therefore blocks the commit; that is the rule working, not the hook overreaching.

## Coding-agent instructions, skills, hooks and settings

The repository is worked on by more than one coding agent (Claude Code and Codex), and they read **one set of files**, so a rule is written once:

- **`AGENTS.md`** is the instructions file. `CLAUDE.md` is a single line, `@AGENTS.md`, which Claude Code expands in place; Codex reads `AGENTS.md` directly. Edit `AGENTS.md`, never `CLAUDE.md`.
- **`.agents/skills/`** holds the skills, one directory per skill with its `SKILL.md`. Codex reads that directory; `.claude/skills` is a symlink to it.
- **`.agents/hooks/`** holds the hooks, wired twice: by `.claude/settings.json` and by `.codex/hooks.json`. Each script reads either agent's payload.

`.agents/hooks/` holds one hook, versioned so a clone gets it and containing no absolute paths: **`fmt-rust.sh`** runs `rustfmt` on the Rust files named by an edit (Claude Code's `Edit`/`Write` give it a path; Codex's `apply_patch` gives it the patch, whose file headers it reads). It resolves paths before limiting formatting to this checkout, and formats with edition 2024, the one all three workspaces use. Formatting errors are reported as hook feedback; the edit remains applied. This is a convenience, not proof that the whole tree passes `cargo fmt --check`: edits through shell commands are not covered, and the standing pre-commit checks still apply.

**Codex hook trust is local.** Project hooks must be reviewed and trusted before Codex runs them, and a changed hook definition requires a new review. Inspect them with `/hooks` in the CLI. A checked-in hook and a successful manual invocation of its script do not establish that the running agent dispatched it; validation of automatic dispatch must use that agent's actual editing tool. See the [official hook documentation](https://learn.chatgpt.com/docs/hooks).

**Versioned vs. local.** Only the shared hook wiring is checked in. Agent permissions, hook trust and personal preferences belong in local user configuration. `.claude/settings.local.json` and `.claude/projects/` are git-ignored.

**Continue from the repository.** Either agent can finish work the other started. The shared rules, plans, decisions, working-tree changes and git history carry the information needed to continue; neither agent's private memory is a prerequisite. Read the relevant plans and inspect staged and unstaged changes before resuming, preserve unfinished edits, and verify outstanding checks. No formal handoff is required. If both agents are active, coordinate changes to the same files and serialize staging and commits.


**What the hooks need on a fresh clone**, beyond the build dependencies above:

- **`jq`** (`sudo apt install jq`), which `fmt-rust.sh` uses to read its input, and a `find` with `-mmin` (GNU or BSD, not POSIX) for the once-every-twelve-hours throttle on its warning. The git hook needs neither — git hands it the event directly.
- **`realpath` with `-e` support** (GNU coreutils on Linux), which keeps formatting inside the checkout even when a path contains `..` or follows a symlink.
- **`cargo` on the PATH of a *non-interactive* shell, with the `rustfmt` and `clippy` components installed.** The PATH is the one that bites: rustup adds `~/.cargo/bin` from a shell profile, and hooks do not necessarily run under one. The components are a separate question — rustup leaves a `cargo-clippy` proxy in `~/.cargo/bin` whether or not the component is there, so finding the binary proves nothing; ask cargo instead. If in doubt, `bash -c 'cargo fmt --version && cargo clippy --version'`, and `rustup component add rustfmt clippy` if either fails.

A hook whose dependencies are missing says so on stderr (once every twelve hours) and then stands down. It never blocks the work — but read the warning, because until it is fixed the check is simply not running.

## Editing this book

The book sources are the Markdown files in `docs/`; `docs/SUMMARY.md` is the table of contents and `book.toml` the config. Build and preview with [mdBook](https://rust-lang.github.io/mdBook/):

```sh
cargo install mdbook --version 0.4.40
mdbook serve     # live preview at http://localhost:3000
mdbook build     # generates ./book (git-ignored)
mdbook test      # type-checks Rust code snippets
```

**Pin the version.** CI and every `.readthedocs.yaml` build fetch the prebuilt mdBook 0.4.40; an unpinned `cargo install` gets whatever is current, and a page that looks right locally can then render differently in what actually gets published. Upgrading means changing all of them together. The prebuilt binary is also the faster route to the same thing:

```sh
curl -sSL https://github.com/rust-lang/mdBook/releases/download/v0.4.40/mdbook-v0.4.40-x86_64-unknown-linux-gnu.tar.gz | tar -xz -C ~/.local/bin
```

The Python client's book is a separate mdBook in `clients/python/docs/`, built by `clients/python/docs/build.sh`. Its API-reference page is **generated** from the package docstrings by pydoc-markdown, so it needs that tool as well — installed in user space, pinned to Python 3.12 because its dependencies lag the newest CPython and 3.12 is also what Read the Docs builds with:

```sh
uv tool install --python 3.12 pydoc-markdown
```

The web client's book is in `clients/web/docs/`, and the chapters the client books share are written once in `clients/docs/src/`, each example in both languages, and built into each by a preprocessor (`clients/docs/README.md` has the markers). Building a client book therefore needs `python3` on the path as well.

The books have to stay current: a change that touches the server and the client surfaces belongs in each book it reaches. See [`clients/python/README.md`](https://github.com/smrg-lm/clausters/blob/main/clients/python/README.md) for the alternatives to `uv` (`uvx`, or a plain `pip install` in an environment that is not externally managed).
