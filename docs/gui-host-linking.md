# Linking the GUI host

The GUI host is usually a program of its own: `clausters-gui`, which a script
drives over [the GUI protocol](gui-protocol.md) and which the
[command-line reference](cli.md#clausters-gui--the-gui-host) describes. It is
also a library, the `clausters-gui` crate, and a Rust program that links it
holds the host in its own process. This chapter is for that program: what the
crate gives it, which features a build carries, and the ways to open a window.
Writing an element the host does not ship is the next chapter,
[Writing an element](gui-elements.md). The precise API is the rustdoc
(`cargo doc -p clausters-gui --open`).

## What linking gives

A program that links the host has two doors of its own, meant to be used
together:

- **`clausters_gui::tree`** builds a widget tree from Rust values, and
  **`Host::define`** takes it. Nothing is written as a document and parsed
  back: the node the builder makes is the same type the JSON parser makes, so
  a tree built in Rust is recorded, drawn, bound and persisted by the same
  steps as one that arrived over the wire.
- **`clausters_gui::register`** adds a leaf the catalog does not have: a type
  implementing `Element`, registered under the `type` name a def calls it by.

The builder does not mirror the widget catalog. There is no typed `knob()`: a
leaf is `tree::node("knob")` with its props, and the props are the ones
[the GUI protocol](gui-protocol.md#the-widget-catalog) lists. What the builder
keeps that a JSON string loses is the type of each value: an `i32` stays an
integer and an `f64` stays continuous, which the wire depends on. A few
containers have a function of their own (`tree::window`, `tree::layout`,
`tree::plane`, `tree::pane`, `tree::field`), each the same as `tree::node`
with that name.

## The dependency and its features

```toml
[dependencies]
clausters-gui = { path = "…" }   # or a git dependency
```

A program that writes an element also names the crates its signatures come
from: `clausters-gui-draw` (the `Draw` batch, the `Metrics` and the `Rect` an
element draws with), `clausters-core` (`OscType`, the values an element
reports) and `serde_json` (the props it is built from).

The features are of two kinds. The **families** are on by default, because a
feature exists so a build can *drop* one and never so it has to ask for it;
the rest are off by default, because each links something heavy or is for one
kind of build only.

| Feature | Default | What it adds |
|---|---|---|
| `midi` | on | Live MIDI input painting a roll's notes: a virtual input port on the desktop. |
| `notation` | on | The `score` element (music notation) and the fill tessellation its glyphs are drawn with. |
| `patcher` | on | The `plane` with boxes and cords: the patcher's graph view and its editing. Without it a `plane` is the plain scroll workspace. |
| `font-atlas` | on | Text drawn with an outline typeface through a glyph atlas. Without it the host draws its 5x7 bitmap face, which stays the floor under every build. |
| `highlight` | on | The `code` element's syntax highlighting (Python and JavaScript). Without it code is drawn in one color. |
| `standalone` | off | An **embedded audio server** linked into the host, which is what lets it run a saved GuiDef bundle with no separate server. It links the server crate (with its SynthDef family), which is the size reason it is opt-in. |
| `standalone-faust` | off | `standalone` with the server's Faust family too, so a bundle's FaustDefs load. Needs libfaust at build time (`BUILD.md`, "Building libfaust from source"). |
| `score` | off | Reading a score file in this host alone (`--score`): the engraver, which links libverovio. |
| `diagnostics` | off | The host's debug notes kept in a release build, for instrumenting one. |
| `apps` | off | The editing applications in the browser build. Natively they are always in. |
| `plugin-clap`, `plugin-vst3` | off | Native plugins in the applications' engine (Linux). |

**A family dropped from a build degrades the way an old host does.** A def
naming an element whose family was compiled out is an unknown type: laid out
and not painted, exactly as a host older than the def draws it. So a program
that only needs controls builds with `default-features = false` and the
families it uses, and nothing else it opens fails because of it.

## A window from Rust

The smallest program builds a host, defines a window on it and runs the event
loop:

```rust,ignore
use std::net::UdpSocket;
use std::sync::Arc;

use clausters_gui::host::Host;
use clausters_gui::tree;

fn main() -> Result<(), String> {
    let mut host = Host::new();
    host.define(
        1,
        tree::window()
            .prop("title", "Mixer")
            .prop("flow", "col")
            .child(tree::node("knob").id(2).prop("label", "amp").prop("max", 2.0))
            .child(tree::node("meter").id(3).prop("bus", 0)),
    );
    let socket = UdpSocket::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    clausters_gui::host::gui::run(host, Arc::new(socket), None, None, None)
}
```

`host::gui::run` owns the window event loop on the calling thread and returns
when the loop ends. Its arguments are what the host listens on and reads
from:

| Argument | What it is |
|---|---|
| `host` | The host, with whatever it was given before the loop starts. |
| `socket` | The UDP front a script may drive this host through. It is always there; a port-0 bind on loopback is a door nobody knows. |
| `bus` | The shared-memory data plane read each frame for meters, scopes and the playhead, or `None` to read zero. `host::gui::open_shm(Some(path))` maps a running server's `--shm` segment (Unix). |
| `tcp`, `ws` | The front's TCP and WebSocket legs, each `(address, largest frame)`, or `None`. |

**A window defined before the loop has no client.** It was not sent by a
script, so its events go to nobody: its controls work, and their values reach
the outside only through what does not need a client, such as a binding to the
audio server (`/gui_bind`, [the GUI protocol](gui-protocol.md#commands)).
Closing the last such window ends the program.

## Hearing the window

A program that wants its window's events is its client, the way a script is,
with no socket between the two. `host::gui::run_local` runs the same loop and
hands the program a **link** before it starts: what is sent through the link
is handled as a script's message, and what the host sends back (each
`/gui_event`, each reply) is handed to the closure the program returns.

```rust,ignore
use std::net::UdpSocket;
use std::sync::{Arc, mpsc};

use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};
use clausters_gui::host::Host;
use clausters_gui::host::guidef::GuiNode;
use clausters_gui::tree;

fn main() -> Result<(), String> {
    let window = tree::window()
        .prop("title", "Heard")
        .child(tree::node("knob").id(2).prop("label", "amp"));
    let json = serde_json::to_string(&GuiNode::from(window)).map_err(|e| e.to_string())?;

    // What the host says arrives on the loop's thread: hand it on and return.
    let (events, heard) = mpsc::channel::<OscPacket>();
    std::thread::spawn(move || {
        for packet in heard {
            if let OscPacket::Message(m) = packet {
                println!("{} {:?}", m.addr, m.args); // /gui_event 2 seq version value
            }
        }
    });

    let socket = UdpSocket::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    clausters_gui::host::gui::run_local(Host::new(), Arc::new(socket), false, None, None, move |link| {
        link.send(OscMessage {
            addr: "/gui_def".into(),
            args: vec![OscType::Int(1), OscType::String(json)],
        });
        Box::new(move |packet| {
            let _ = events.send(packet);
        })
    })
}
```

The link may be kept and used from any thread (`send`, and `quit` to end the
loop). From there the conversation is the protocol's: an event is a proposal
the program answers as any owner does
([Answering an event](gui-protocol.md#answering-an-event)), and a `/gui_set`
through the link changes what the window shows.

## An audio server behind the host

The host has an optional client leg into an audio server, which bound widgets
send through and which the views that read a server buffer ask:

- **A running server**, over UDP: `Host::new().with_server(ServerLeg::connect(addr)?)`,
  the library form of the binary's `--server`. Its shared segment, mapped with
  `open_shm`, is the `bus` argument above.
- **An embedded server**, in the same process, with the `standalone` feature:
  `host::native::embed::EmbedServer` boots one, and
  `Host::with_server_link(ServerLink::Embed(server))` attaches it. Its own
  segment is `EmbedServer::bus_source`.

Booting a saved **GuiDef bundle** against an embedded server (its defs, its
MIDI bindings, its boot preset, the bundle's ids allocated as a page allocates
them) is what the binary's `clausters-gui --standalone <name>` does, in a
build with the `standalone` feature. That is the ready way to run a bundle as
an application; the [command-line reference](cli.md#clausters-gui--the-gui-host)
says where the bundle is looked for.

## With no display

`host::gui::run_headless` takes the same arguments as `run` and draws every
window offscreen, on any adapter a software one included: a script can capture
a window, play a hand to it and type into it with nothing on the screen.
`host::gui::can_draw_offscreen` says first whether an adapter answers. And
`run_local` takes a `headless` flag that does the same for a program that is
its window's client, which is how a program is checked by a test.

## In a page

The same host compiled for the browser is the web client's: a page mounts it
on a canvas and drives it through the same protocol. That is the web book's
subject, in its chapters on the GUI and on components, and nothing a page
needs is linked by hand.
