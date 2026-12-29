# Writing an element

The GUI host draws a fixed catalog of widgets, and a program that links it
(see [Linking the GUI host](gui-host-linking.md)) can add a leaf of its own:
a type implementing the `Element` trait, registered under a `type` name. Every
def that names it then gets it, whether the def was sent over OSC by a script
or built in Rust. This chapter says what an element is, what the host asks of
it and gives it, and where the boundary of the door is. The trait's methods are
documented one by one in the rustdoc (`clausters_gui::element`), which is the
reference; the crate's `examples/custom_element.rs` is a whole element, a pad
of cells a press lights one at a time, in a window of its own.

## What an element is

[The GUI protocol](gui-protocol.md#the-model-containers-axes-and-elements)
sorts every `type` into three kinds:

- a **container** owns axes and so a coordinate system its children are placed
  in (`window`, `layout`, `plane`, `field`);
- an **element** draws against the axes of the container holding it, and owns
  no navigation;
- a **control** is an element with a value and no axis.

What a program can add is an element or a control. A container is not
extensible: the layout pass places children into every coordinate system the
host has, so it has to know each one, and a coordinate system from outside the
crate would be a much larger promise than a leaf. The same line runs through
everything below. **A container arranges and defines a space; an element
draws in one**, and nothing outside an element has to know what it is.

The built-in leaves are written against the same trait, through the same
methods. A built-in is found in the host's own table and a registered element
in the registry, and that lookup is the only difference between them.

## The smallest element

Four methods have no default:

| Method | What it answers |
|---|---|
| `set(&mut self, key, value) -> bool` | One prop applied, at construction and at every `/gui_set` alike. Returns whether the key was this element's; an unknown key returns `false`, and the host logs it. |
| `draw(&self, d: &mut Draw, ctx: &Ctx)` | What it looks like, into the window's one batch of triangles. |
| `kept(&self) -> &'static [&'static str]` | Which of its props are kept when its window goes (see [What is kept](#what-is-kept)). An element that keeps nothing says so with `&[]`. |
| `clone_box(&self) -> Box<dyn Element>` | A copy of itself. The widget tree is `Clone`, so a boxed element has to be too. |

Every other method has a default that is the same as not having the
capability: no size of its own, no value, no press taken, nothing read from
outside. An element overrides what it is.

It is built by a **constructor**, a plain function from the def's props (and
the bulk blobs trailing a `/gui_def`) to the boxed element:

```rust,ignore
fn from_props(props: &Map<String, Value>, _blobs: &[Vec<u8>])
    -> Result<Box<dyn Element>, String>
{
    let mut pad = StepPad { steps: 4, count: 0 };
    for (key, value) in props {
        pad.set(key, value);
    }
    Ok(Box::new(pad))
}

clausters_gui::register("step_pad", from_props);
```

Building from the props through `set` keeps construction and a later
`/gui_set` on one path. An `Err` is a malformed node, reported as a built-in's
is.

## Its name on the wire

The name given to `register` is the `type` a def writes. Three rules hold it:

- **The built-ins are matched first.** A name that collides with one is
  accepted and never consulted, so a registration cannot change what a def the
  host already understands means. Registering a name again replaces the
  earlier registration, and `unregister` drops one.
- **A name nobody registered is an unknown type**, laid out and not painted,
  which is what a host older than the def does with it. A def that names an
  element a running host lacks degrades instead of failing.
- **The registry is per thread.** The host's core is single-threaded, so an
  element is registered on the thread that builds the trees (natively the one
  that runs the event loop), before the first def that names it.

A script reaches a registered element with the clients' generic `node`
builder, the type and its props, since no client catalog can know it. Its
props are its own, so they are not in the
[widget catalog](gui-protocol.md#the-widget-catalog), and the only reference
for them is the element's.

## What the host asks, pass by pass

The host lays out, draws, queries and plays a hand to its windows in separate
passes, and each pass asks every element one question. The methods are those
questions:

| The pass | The method |
|---|---|
| applying a prop | `set` |
| the layout | `natural`, `floor`, and `hug` inside a container fitted to its content |
| the draw | `draw`, and `draw_over` for an overlay inside its placement (a hover readout) |
| a `/gui_query`, and the value an event reports | `value`, `info` |
| a press, the drag that follows, the button coming up | `press`, `drag`, `release`, and `hit_area` for the shape the pointer is tested on |
| the wheel | `wheel` |
| the keyboard | `accepts_focus`, `key` |
| what the window reads from outside | `needs` |
| what a frame advances with no message arriving | `tick`, with `draw_live` for what it draws from that |
| a clip's body | `body_role`, `draw_body` |
| what a window keeps | `kept` |

Around these the trait has methods for the less common cases (a context menu,
a list the host opens for it, a drag that carries something to another
element, a voice it asks the host to sound); the rustdoc lists them all.

## Its size

`natural` answers how big the element wants to be on each axis, `None` for
elastic, as a pair of `Option<f32>`. It is **pure over the size roles and the
element's presentation props**, never over its data: a size that read the data
would turn every `/gui_set` into a relayout of the window. Derive it from the
`Metrics` it is given (the host's table of size roles, at the placement's
scale), never from a literal of its own, so the element follows the window's
density as the built-ins do.

`floor` is the smallest size at which it still says what it is: the part of
its natural size a strip short of room may take back. A control with a label
floors without its label strip and keeps its body. An element that offers
nothing keeps what it asked for, which is the default.

`hug` is the one size that may read what is drawn, and it is asked only by a
container fitted to its content (`hug`). Even there it reads a prop that
settles when it is set (a caption, a list of options) and never a value being
written, or the element would resize under the hand writing it.

## What a draw is given, and what it is not

`draw` receives the batch it draws into and a context:

- **`Draw`** is the window's one mesh of flat triangles together with the
  theme's color roles and the size roles. An element draws with those roles,
  never with a color or a size of its own, so a theme changes it with
  everything else.
- **`Ctx`** is where it is: the rect it was placed in, the size roles at that
  placement, the zoom of a `plane` it stands on, whether it holds the
  keyboard focus or has the pointer over it, the clip of a scrolled container,
  and, inside a container with a time axis, that axis (below).
- **`Ctx::world`** is the outside as the frame reads it, identical for every
  element: the control buses and their levels, the server's node trees, the
  sample rate, the clocks the playheads are drawn from, the pointer, and the
  navigation groups.

What it is not given is its own state: an element holds that itself, and what
crosses the boundary is only what no widget owns. A gesture is given less
still. `press`, `drag` and `release` receive an **`Input`** (the placement,
the modifiers, which press in a run of clicks this one is, the axis it was
placed on) and **no world**, because a gesture changes the tree the world is
read from. An element reads the outside when it draws, and moves itself when
it is dragged.

## What it reads from outside

What an element reads from outside itself it declares in `needs`, and the host
gathers every element's declaration to decide what the window subscribes to.
The fields of `Needs`:

| Field | What it declares |
|---|---|
| `buses` | Control buses read each frame. |
| `levels` | Audio buses whose block level is read, which costs no recording. |
| `taps` | Audio buses whose samples are read, which the server records into a ring first; `retention` is how many seconds of each it keeps. |
| `node_groups` | Server groups whose node tree it draws. |
| `animated` | Redrawn every tick with no data arriving. |
| `clock` | Reads the engine's sample clock. |
| `live` | Everything it draws from what moves is in `draw_live`, so the rest of the window's picture is kept between ticks. |
| `midi` | Reads live MIDI: every input, or the one it names. |
| `bulk`, `takes` | Data too large for the wire: a take, a peak cache, a server buffer, read through local shared resources. |
| `slot` | A GPU slot, for a picture that cannot be drawn into the shared mesh. |

The declaration is per element and says what *it* reads; the host merges the
declarations and keeps one subscription for the window. So an element added
later teaches nothing to the code that subscribes.

## The hand

A press is offered to the element under the pointer, inside the shape
`hit_area` declares (its rect by default, with the host's hit slop added).
`press` answers with a **`Claim`**:

- `Claim::Decline` hands the press back, as empty space does.
- A taken press (`Claim::take()`, `Claim::value(v)`, `Claim::events(e)`)
  **holds** it: every motion goes to `drag` and the button coming up to
  `release`, however long that takes. The window is redrawn.

**The drag's state is the element's, and the sequence is the host's.** What a
drag means (a position becoming a value, a travel from where the press found
the value, a cord that means something only where it is let go) is decided
in the element, which holds the state. The gesture machine keeps only the
order of press, motion and release, which is why a gesture behaves the same
in a native window and in a page. What the machine does that an element
cannot is asked for on the claim: `edge_scrolling()` keeps the drag going
while the hand is held past the edge of the axis, panning the axis under it,
and `marquee()` lets the machine sweep a rectangle and ask the element what
it caught (`select_in`).

`release` is told whether the pointer was still on the element, by the same
shape and slop the press was tested on: that is what separates a click from a
press the hand slid off.

The keyboard goes to the element that holds the focus. An element that can
hold it says so in `accepts_focus`, and its `key` returns `Some` to consume a
key or `None` to let it fall through to the window's own bindings. The host
draws the focus ring; what being focused means inside the element (a caret)
reaches it as `Ctx::focused`.

## How an edit travels back

**The host owns no data.** A sample belongs to a source, a note to whoever
holds the sequence, a control's value to the script that reads it. So an
element never writes anywhere: what it returns from a press, a drag, a
release or a key is **`Events`**, the `/gui_event` messages to send for it,
each in the owner's terms.

- A control reports its value: `Events::value(v)`, or `Claim::value(v)` on the
  press. The same value is what `value` answers to a query.
- A view that edits data reports a payload under a tag naming what was edited:
  `Events::message(vec![OscType::String("notes".into()), ...])`. It is always
  flat values on `/gui_event`, never a new OSC address.
- What the hand did, as against what the widget is worth (a press, a click),
  is an interface event: `Events::and_interface`.
- An edit the element refuses is said with `Events::refused(verb, why)`.

**An edit leaves when the hand lets go.** A drag moves what it holds and the
element draws that as it goes, but the edit reported is the one `release`
returns, whole: reported per frame it would be a hundred undo steps and a
hundred round trips for one gesture. What is reported as it goes is what is
not an edit (a view panned, a selection swept).

The event is a **proposal**. The owner applies what it can and answers with
the state it now has; the host draws the proposed state until the answer
arrives and then adopts the answer, whether it took the edit, changed it or
refused it ([Answering an event](gui-protocol.md#answering-an-event)). An
element therefore never needs to know whether its edit was accepted: what the
owner sends back arrives through `set`.

## In a container's body

A container with a time axis may hold an element as one of its **bodies**: a
clip's samples, the notes over them, the automation over both. An element
fills one by answering `body_role` with a `BodyRole`, a closed set that
belongs to the container: an element chooses among the roles and cannot add
one. The container keeps where the role sits, the order the bodies are drawn
in and the edits of the clip itself; the element says only which role it
fills.

Placed so, an element is handed the container's axis, as **`Ctx::time`** when
it draws and **`Input::time`** when it is pressed: the visible window of the
axis, its span, the shared selection, the playhead and the position cursor,
and whether this body is the container's active layer. The same element is
then both a view of its own, standing on its rect and drawing its own chrome,
and a body, drawn by `draw_body` against an axis it does not own and with no
chrome. A drag on a body reads its axis from `Input::time` at every step,
because the axis may have moved under it.

Which of a container's layers a press belongs to is asked of each with
`layer_hit`: the element answers `true` only on what it holds (a break-point,
a note), and the pixels it draws nothing on stay the container's.

## Capabilities that are the exception

Some questions mean something only to some elements, and they are asked
through a door that answers `None` for every other one: **`samples`** for an
element that holds samples (their shape, which buffer they came from, how a
write lands on them), **`on_axis`** for one on a shared time axis (how far its
content reaches, what it reserves beside the axis, the rows it stacks),
**`measured`** for one that measures its own horizontal axis (a spectrum's
frequency), and **`slotted`** for one whose picture is drawn through a GPU
slot. An element implements the ones it is; the traits are in the same module,
and the built-in signal view is the element that implements them all.

## What is kept

A window that names itself with a `remember` prop keeps, when it goes, the
state of each of its widgets that names itself the same way. `kept` lists the
props an element keeps: the ones a hand changes and a later run should find as
it was left, among those `info` (or `value`) reports and `set` takes. Keeping
reads them through the query and restoring writes them through `set`, so an
element adds no code to be kept, only the list.
