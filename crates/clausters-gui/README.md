# Clausters — GUI client track

[![Server book](https://readthedocs.org/projects/clausters/badge/?version=latest)](https://clausters.readthedocs.io/)
[![Python client book](https://readthedocs.org/projects/clausters-python/badge/?version=latest)](https://clausters-python.readthedocs.io/)
[![Web client book](https://readthedocs.org/projects/clausters-web/badge/?version=latest)](https://clausters-web.readthedocs.io/)

📖 **Documentation:** [The GUI protocol](../../docs/gui-protocol.md) in the
[server book](https://clausters.readthedocs.io/) (the `/gui_*` wire reference)
· [Python client book](https://clausters-python.readthedocs.io/) (driving it
from Python) · [web client book](https://clausters-web.readthedocs.io/)
(driving the host in a browser, on a canvas)

The scriptable GUI host for the [Clausters](../../README.md) audio server: a
language client sends a **GuiDef** — a widget tree as JSON riding OSC — over
the `/gui_*` vocabulary, and the host renders it, feeds it live server data
(shared-memory control buses, audio taps, buffers), and sends value changes
and edits back. A platform-agnostic core (widget model, layout, signal logic,
flat-geometry drawing) sits behind small traits, with two fronts: the
**native** host (winit + wgpu) and the **browser/wasm** host on a canvas.

This crate is a member of the `clausters` workspace, whose default member is
the server, so a plain `cargo build` at the repository root does not build the
host: name it (`-p clausters-gui`) or build from this directory. Either way
the artifacts land in the repository's `target/`.

## Quick start

```sh
cargo build --release -p clausters-gui
./target/release/clausters-gui          # the host; UDP+TCP on port 57210
./target/release/clausters-gui --help   # ports, --server, --headless, --standalone…
```

Then drive it from a client over OSC — see
`clients/python/examples/panels/controls.py` (its windows) and `hosts.py`
(the host itself), or the `clausters.gui` Python submodule, which builds GuiDefs
and launches the host for you (`Session.gui()`).

> Testing through the Python launcher? The editable package's **bundled**
> binary in `clients/python/clausters/_bin/` wins over this workspace build —
> refresh it (or set `CLAUSTERS_GUI_BIN`) after rebuilding. See the repo
> `AGENTS.md` / `clients/python/README.md`.

**Watching what the host says to itself** is the other opt-in. The window's
status bar shows what the hand did and what was refused in every build; the
host's own notes about its working — a key no element claimed, and whatever
else is instrumented — are compiled out of a release, arguments and all. A
debug build has them. To get them in a *release* host (the binaries the Python
launcher stages are release ones, which is where a manual test actually runs):

```sh
cargo build --release --features standalone,diagnostics --bin clausters-gui
CLAUSTERS_GUI_BIN=$PWD/target/release/clausters-gui  python your_example.py
```

Click the bar to open it: the notes sit in the same log as the gesture that
produced them.

**Text is drawn with a real typeface**: the crate's `font-atlas` feature, on
by default, is a glyph rasterizer and one atlas texture per window, and the
host carries the faces it draws with -- a subset of DejaVu Sans and one of
Noto Sans Devanagari it falls back to, compiled in (`assets/fonts/`, with
their licenses and the script that makes them), the same in a native window
and in a page -- and shapes the text before it draws it (`font::shape`). To
draw with another, name it:

```sh
./target/release/clausters-gui --font /usr/share/fonts/truetype/noto/NotoSans-Regular.ttf
```

Nothing else changes: the sizing table never followed the typeface, so the same
GuiDef lays out identically with any face. A build without the feature
(`--no-default-features --features ...`) draws with the embedded 5x7 bitmap
face, the floor under every build.

**What a build pays for** is the rest of the feature set. Two element families
are optional and **on by default** — `notation` (the `score` element and the
`lyon` tessellation behind it) and `patcher` (the `plane`-with-boxes graph
view) — so a program that links this crate for its controls can drop what it
never draws:

```sh
cargo build --release --no-default-features --features midi
```

A family compiled out drops its rows from the element table, and a def naming
one becomes an unknown widget: laid out, not painted — exactly how a host older
than that def already behaves, so a slim build has no new failure mode to learn.
(`plane` is the one shared name: without `patcher`, a patcher node reads as the
scroll workspace it also is.) `midi` (live note painting) is default too;
`standalone` / `standalone-faust` (an embedded audio server) are not, because
they link the server crate.

Since CI only ever lints the default set, **`./check-features.sh`** runs the
matrix — clippy, rustdoc, the wasm gate and the suite over the floor, each
family alone, and both text and standalone builds — and `scripts/check-wasm.sh
gui`, at the repository's root, is the browser-readiness gate it calls.

Two standalone prototypes double as demos of the rendering machinery:
`cargo run --release --bin waveform` (a navigable GPU waveform of a large
buffer) and `--bin spectrogram` (the STFT view sharing the same navigation).

## The widgets

The vocabulary, grouped; every widget, its props and its edit-back events are
specified in the [widget catalog](../../docs/gui-protocol.md#the-widget-catalog):

- **Containers & static** — `window`, `panel`, `label`, `text`.
- **Controls** — `slider`, `knob`, `number`, `button`, `toggle`, `menu`.
- **Live views** (read the server every frame) — `meter`, `scope`,
  `phasescope`, `spectrum`, `nodetree`, `canvas` (a script-supplied WGSL
  shader).
- **Signal views** — `waveform` and `spectrogram` (editor-grade, zoom/pan,
  linked navigation), `plot` (static measurement), `bpf` (a drawable
  break-point envelope, played by the server's own shape math).
- **Multitrack & graph** — `track` / `clip` (the multitrack editor's lanes),
  `pianoroll`, `graph` (a patcher of a bus-wired node graph).
- **Notation** — `score`, an engraved page the client sends as a display list of
  glyph outlines and primitives (the host reads no notation format), clickable
  and editable by the `xml:id` each primitive carries.

How the host is structured module by module — and the recipe for adding a
widget — is in the developer guide (below), not here.

## Documentation map

| What you want | Where it lives |
| --- | --- |
| The wire: `/gui_*` commands, the GuiDef document, props, edit-back events | [`docs/gui-protocol.md`](../../docs/gui-protocol.md) |
| Linking the host into a Rust program: the crate's features, a window from Rust, hearing its events | [`docs/gui-host-linking.md`](../../docs/gui-host-linking.md) |
| Writing an element of one's own: the `Element` trait, its registration, what the host asks and gives | [`docs/gui-elements.md`](../../docs/gui-elements.md) |
| Development: the host's structure, module map, how to add a widget | [`docs/architecture.md`](../../docs/architecture.md), "The GUI host" |
| Usage from Python: the arrangement and the multitrack editor | the [Python client book](https://clausters-python.readthedocs.io/), the document chapter |
| Crate API reference | `cargo doc --no-deps` |
| Roadmap | [`PLAN.md`](PLAN.md) |
