# The document and the applications

Part of the [design record](../decisions.md), whose index lists every
entry's title.

## The multitrack editor: beats in the data, samples on the axis, and one converter

The arrangement places elements in **beats**; the multitrack view places
clips in **timeline samples**. Two units, and the temptation is to pick one. Both
are load-bearing:

- **The view must be in samples.** A clip's body *is* audio data, and the
  placement work established that a member's data sample 0 sits at its `offset`.
  A take placed at its own frame count then lands 1:1 on the axis, and its
  waveform draws where it sounds. In beats, every body would need a scale factor
  that only the client knows.
- **The arrangement must be in beats.** Its elements are musical, tempo-relative,
  and they render onto a beat clock. Baking a sample rate into them would tie a
  composition to one engine.

**Decision:** keep both, and make the **editor driver the only converter** — one
beat is `sample_rate / tempo` timeline units. It is also where a *musical* `quant`
becomes the lane's pixel-drag grid, so the grid a clip is dropped on is the grid
the arrangement re-schedules on. The arithmetic itself is the core's
(`beats_to_secs` → `secs_to_samples`), never a second implementation, so a port
inherits it.

**Consequence:** `clausters.form` stays pure and transport-agnostic (it is the
piece a future TypeScript client factors into `clausters-core`), the host stays
unit-free (it only knows "timeline units"), and the whole conversion is a handful
of lines in one client module. Its dependency arrow is one-way — the editor
imports the arrangement, never the reverse — the same call that moved the envelope
point helpers out of the GUI submodule so `seq` would not depend on it.

**Amended once the claim was read back: a length is not an onset, and only one
of them is musical.** "The arrangement is in beats" was true of *placement* and
false of *length*, and storing a length in beats is a claim about it — the number
never changes, so what changes when the tempo does is the seconds it is worth.
That is exactly right for a note and false for anything whose seconds were fixed
before the model saw it: a take's length is `frames / sample_rate`, and at double
tempo an event freed after that many beats cuts the recording in half. Measured
before it was changed, on a 96 000-frame take at 48 kHz: `dur` 2.0 sounds its two
seconds at tempo 1 and is freed after one second at tempo 2 — half the take.

So the rule is two rules, and the body says which applies: **an onset is in the
unit of what contains it** (beats, always, here) and **a duration is in the unit
of the element's own data** — seconds for a `Vector`, a `Segments` and a curve,
beats for a `Clang`, a `Sequence` and a `Track`. Nothing new is stored;
`duration_unit` derives it from the body, in the document crate and in both
clients alike.

Two things follow, and both are where the old single-unit claim had put
something. **The conversion belongs to the flattening**, not to the tree:
`flatten` takes the clock's tempo and converts as it lays each item down, because
a timeline is a list ordered by *one* number and cannot hold two bases — which
leaves `TempoClock`, `Playhead`, `Event.dur`, patterns and the editor's ruler and
snap exactly where they were, in beats. And **the converter holds two ratios
rather than one**: `units_per_beat` (`sample_rate / tempo`) for an onset,
`units_per_second` (the rate) for a length in seconds. A take is then drawn as
wide as it sounds at any tempo, and the grid still catches only what is musical —
which is also why the crate's `Place` snaps an offset and leaves a take's seconds
alone.

## A buffer sounds through an instrument, not by itself

Rendering a `Buffer` element was deferred with a note that it "needs an
instrument". The temptation on picking it back up was to give the arrangement a
built-in sampler def.

**Decision:** a buffer is **data**, and it sounds through the def *named to play
it* — `Buffer(buf, instrument="take")`, whose event carries the buffer number in a
`buf` control. A buffer with no instrument is still a perfectly good element: it
draws in the editor and contributes its extent, but emits no event.

**Consequence:** `clausters.form` ships no DSP and no def of its own (it stays the
client-side structure it claims to be), the instrument stays the user's — any def
that reads a buffer works, at any quality — and the "data vs. process" split the
layer is built on holds at its most tempting exception. The one concession is
practical: such an event sets `legato = 1` so a take sounds its whole length,
where a note's default would cut it short.

## The arrangement model: five primitives, one recursive group

A sequencing layer (a timeline of items, a playhead) is enough to *play* music
and not enough to *compose* it. A composition is an element inside an element — a
phrase inside a section, a take against a melody, a generator that has not been
evaluated yet — and the client had no name for that. The question was what to add.

**Context.** The tempting answer is a bag of editor types: an audio clip, a MIDI
clip, an automation lane, a folder track, each with its own fields, its own view
and its own rendering path. That is how a DAW grows, and it is also why a DAW's
granularity stops where its type list stops: you can edit a clip, but not "the
inside of that clip at the level you happen to care about".

**Decision.** A closed algebra instead of a type list. An **element** is anything
bounded that produces a unit of meaning — in one of two modes, and this is the axis
the layer turns on: **generated** (the rendered thing, editable data) or a
**generator** (the algorithm that renders it). Evaluating the second into the first
is the *change of state* — and it is a compositional act, not an optimization: what
separates the two modes is not data versus process but what can be *done* with
them. A generated element is random-access (an audio file plays backwards, slices,
edits in place); a generator is forward-only (it evaluates, in order, and that is
all). Bouncing is what turns something you can only produce into something you can
manipulate. An element carries only two temporal
properties — an *onset* and a *duration*, either of which may be absent (which
gives it a temporal *character*: a segment, a punctual event, a relative segment,
or a pure abstract context). There are exactly **five** kinds, and each is a thin
adornment over something the client already had, never a reimplementation of it:
an **Event** (parameters in one action), a **List** (strict order, no concrete
time), a **Buffer** (a list at constant time), a **Set** (mixed placement — a
track), and a **Function** (a *process*: server DSP, or a generator of sequences).
The one genuinely new structure is the **Group**: a recursive placement of
elements by offset, in two kinds — *concrete* (a relation in time) and *logical*
(a relation of processing, wired by buses). A group's temporal
relation (successive / simultaneous / mixed) is **derived** from where its members
sit, never declared.

Two consequences of the shape are load-bearing:

- **Rendering is a change of state, not a second engine.** Rendering flattens
  the tree — accumulating nested offsets into absolute beats — into the flat
  timeline the client already plays, bouncing any contained generator in the same
  pass. RT and NRT differ only in the destination, so the offline render stays
  sample-identical to what was heard.
- **The base level is the view, not the data.** How coarse or fine a group is
  shown (a summary rectangle, or its members resolved into lanes) is a property of
  the *look*, so the same structure serves the whole scale from a section to a
  note to a parameter — which is the granularity a type list cannot reach.

**Consequence.** The layer is pure and transport-agnostic: no DSP, no protocol, no
GUI — the piece a future client factors into the shared core. It carries the
temptations too: a `Vector` is data and sounds only through the *instrument* named
to play it, and a logical aggregate emits the bus-wired configuration the server
already expresses (a `GraphDef`) rather than a wiring language of its own. Both
exceptions were resolved in the algebra's favour, and both are recorded above.

## Windows all the way: a cut refers, and what two windows share lives beside the tree

A cut is a **window**, not a rewrite: both halves read the contents they always
read, and lengthening either one brings back what the cut hid. That is why a
split can be undone by a join, and why trimming a take back out gives its frames
again. It held for samples from the start and it did not hold for notes, and the
difference is where the contents live.

**Context.** A vector's samples are *outside* the document — a `SourceRef` names
them and a session's table says where they are — so two windows onto one take are
two references and nothing is copied. A track's notes are *inside* the document,
as nodes, because a note has to be addressable: an intent names it, a log
inverts it. So writing two windows onto one timeline wrote every note twice,
with the same ids in each. The format tolerated it (`duplicate_id` refuses two
*different* nodes under one id, and identical copies are not that), which is
precisely why it was invisible: it stayed consistent while the two halves shared
one object in memory, and came apart on reopening, where each half got a
timeline of its own and the two drifted from the first edit.

**Decision (2026-09-03, the user's, over two alternatives).** Windows all the
way. A window is onto samples **or onto a node** (`SegmentSource`), and the node
it names lives in **`Document::content`** — beside the tree, not in it, because
the tree is *placement* and content is what placements read. One id space for
both halves, so a window and an intent name a node the same way, and the finders
an intent uses reach content as well as the tree.

**The alternatives, and what they cost.** *A split that clones* — each half gets
its own copy of the notes, nothing collides, the crate never changes — was
rejected because it takes the property the whole layer is built on: a cut would
delete rather than hide, dragging a half's edge back out would bring back
nothing, and a join would stop being a split's inverse. *Leaving it* was
rejected because the live model and the written one disagreed, which is the one
disagreement a save cannot survive. The clone is worth having as **its own
verb** — "make this stretch a structure of its own" is a real act, and the
absence of it is what made a split feel like it should copy — and it is written
down as one rather than as the answer to this (`crates/clausters-apps/PLAN.md`,
`X9.1`, since 2026-10-01).

**Consequence.** The client writes a timeline **two elements hold** as content
and each reader as a window naming it; a timeline one element holds is written
exactly as before, because the table is for sharing and not for tracks. Every
document written before this reads back identical: samples are the object a
`SourceRef` already was, a node is `{"node": id}`, and `content` is skipped when
empty. What a join across *different* timelines makes — a run of windows over
several nodes — is now expressible, and is the next thing to build on it.

## A view is configured by what it holds, and the arrangement is not the norm

`clausters.form` is the layer that *places* things in time, and because it was
the last big piece to land it started being read as the centre of the client:
the type a value has **there** was taken as the answer to questions that are not
its. It is not the centre. The structures are — samples, notes, events, curves,
segments — and they exist, are edited and are drawn with no arrangement anywhere
near them (`edit(x)` opens a buffer, a timeline or a curve on its own).

**Decision.** The arrangement is a **secondary, specific module**, and every
visual abstraction is independent of it. A clip, a lane, a roll, a waveform are
**views**, and a view is **configured by what it holds**: the drawing and the
edits it admits are derived from the structure inside it, never from which class
built it and never from where in a tree it sits. The wire has said this since the
model replaced the widget catalog — a `field` carrying a placement *is* a clip,
and no type on it spells "audio clip" or "midi clip" — and the same rule governs
the client side of the seam.

**What it rules out, concretely.** An edit action may not be gated on an
arrangement class. The question a split, a join or a trim asks is about the
contents: *does this have an addressable time axis?* Samples do, a timeline of
notes does, a list of events does, and a run of segments does — so all of them
cut and join, by the same action with the arithmetic of their own unit. A
**generator** is the one thing that genuinely refuses, and even that is not "it
cannot be split" but "not until it is rendered", which is the change of state the
model already names. An `isinstance` against `Vector`/`Segments` standing where
that question belongs is a defect, and it is how one action comes to be written
once per type: exactly the per-door drift the auto-fit, the placement and the
selection each had to be unified out of.

**Consequence.** Where a structure that is *general* was filed under the
arrangement, it moves. `Segment`/`Segments` are what cutting anything on a time
axis produces — a signal, a sequence, a track — so they belong beside the
structures rather than in `form/formelement.py`, and every client binds the same one.
And a picture that layers, collapses or refuses is answering a property of its
contents; when it answers a property of the tree instead, the tree has leaked
into a view.

## A pass ends in the playhead's data, and every view drives one transport

Two facts kept being re-derived by every script that plays into a view.

**When does a pass end?** `Playhead`'s feeder returned when the timeline drained
but left the playhead marked as running, so `playing` kept answering yes forever
after the last item and `position` kept interpolating off the end. Each caller
timed the end itself, differently: the score view compared against the last
note's onset plus its length, the multitrack against the composition's extent,
both polling every frame or two. The fix belongs where the fact already is — the
feeder knows it drained — so the drain records it: `playing` goes False and
`finished` says the end is why, as against a `stop` by hand.

It **records** rather than announces. A callback would fire on the clock thread,
which is the one thread a client must never do work on, and the work a transport
does at the end is exactly the wrong kind (a widget update, a socket write). A
flag read from the script's own loop keeps the clock thread free and costs a
comparison. It is also the scan that ends, not the sound: a loop never finishes,
and the last item keeps sounding for its own length — a playhead schedules
items, it does not wait for them.

**What plays a view?** The transport — play, pause, stop, locate, plus the two
numbers the line is made of — is not about what a view draws. `playhead_at` is
one anchor on the engine's sample clock that the host sweeps from; the static
`playhead` is where a stopped transport sits. Both are the same for a lane, a
piano-roll and an engraved page. So there is **one** `Transport` (now `PlayheadSync`), and a view
contributes exactly one thing to it: the unit its static cursor is placed in
(timeline samples for a lane, score milliseconds for a page). What each view
still owns is what a pass *is* — a render of the arrangement, a timeline built
from the engraved notes — which enters as a callable, not as a subclass.

The alternative, a transport per view, is how a client ends up with three of them
that disagree about the end of a piece — which is precisely what was found:
one of the two copies corrected the anchor for the server's latency and the
other did not, so its line ran early by exactly that much. A port keeps the
shape: the arithmetic is small, but its being in one place is the point.

## A client's transport is not the applications' one, and its arithmetic is the core's (2026-11-28)

The arithmetic the entry above put in one place per client was in two, one per
language: the line's anchor on the sample clock, the tail a pass rings on after
its scan ran out, the decision that it has ended, and under them the timeline's
plan -- its items by beat, the entry rule (an item *at* the beat a pass stands
on is still to come or has played), the next onset, a loop's wrap. It is now
`clausters_core::timing::timeline`, and each client keeps what is its own: the items,
which are its objects, the clocks that wake a pass, the composition of a tree's
passes, and the host messages that draw the line.

The other question was whether a client's transport *is* the applications'
one, `clausters_apps::transport` over `clausters_editing::pass`, so that one of
the two could go. It is not, and neither goes. An application's playback plays
a document **on a server transport**: the engine holds the position, a locate is
one command, and what the crate answers is the steps that carry a verb out. A
client's `PlayheadSync` keeps a view's line in step with what a *script* plays,
which is most often a timeline on the client's own clock -- a pass of language
objects the engine never sees, with an end only the client can notice. Where a
script plays on a server transport (`head_clock="transport"`), the two already
meet where they should: in the transport itself, driven by the same commands.
What would be shared beyond that is a pass of client items, and the
applications have none.

## One document, and sources nothing overwrites

Three parties touch a composition's data and each is good at a different thing.
The **GUI host** has the hand: it draws, it hit-tests, it knows where the
pointer is. The **client** has the algorithms: it generates, it iterates, it
scripts. The **server** has the samples: buffers, and the audio thread that
reads them. Giving any two of them a copy of the model is how the three drift,
and the drift is silent — a note springs back, a clip lands half a grid step
from where it was dropped, an undo writes a state nobody was ever in.

MVC does not settle this, and saying so is the useful part: the pattern assumes
the view *displays*, and every one of these views **edits**. Once a view edits,
"the model" stops being one thing and starts being whichever copy the last
gesture happened to touch.

What settles it is splitting four layers that were being called one:

- **Sources** — the samples. Never overwritten, ever: not the user's file, not
  the session's own. A destructive edit is not an exception but the clearest
  case, because it writes a *temporary* source of its own and the composition
  takes the result only when the edit is confirmed.
- **The document** — the description of what plays when. This is the only thing
  that is "the model", and calling anything else that is what disfigures the
  pattern. Undo lives here, beside the data it inverts.
- **Presentation** — waveforms, peak pyramids, engraved pages, spectrograms. All
  derived, all **invalidated rather than synchronized**: a derived thing that is
  kept in step is a second model with extra steps.
- **Screen state** — zoom, scroll, a selection in flight, a pending overlay.
  Never persisted, never logged.

This is what every audio editor already does and none of them writes down as
such: a DAW's regions reference source files nobody rewrites, and a destructive
sample editor makes the source cheap to replace rather than making the edit
destructive in place. Our own wire had already stated half of it —
`/buffer_setRange` keeps a buffer's shape and fails rather than clamping past
the end — without anyone noticing it was a rule about ownership.

The document is a **Rust crate** (`crates/clausters-document`) rather than a
module of the Python client, and the forcing argument is not parity but the
`standalone` host: it edits with no language attached, so either the model
exists somewhere it can reach or there are two implementations of it in two
languages. The clients then **round-trip the format** rather than holding
handles into a Rust object graph — one function across the ABI instead of an
accessor per field of a tree — and what makes that safe is the crate's central
discipline: it is the only thing that applies an edit. A client does not apply
and then report; it hands over the document and the intent and receives the new
document plus the outcome.

## An id names one node, and a repeated one is refused only when the two differ

A node id is minted by whoever writes a document and every intent addresses a
node by it. Two nodes carrying one id is therefore not a cosmetic defect: the
crate's lookup applies the intent to the first match while the client that sent
it keeps the last in its own index, so one gesture writes two places and the
thing the hand moved springs back. It was reachable by ordinary authoring, from
a direction nobody had looked at — ids are stamped on the element object and
numbering starts at 1 for every root, so two arrangements built in one script
both hold 1, 2, 3, and samples authored in one and used in the other arrives
carrying a number a different element there already holds.

**The fix is in two places because the failure has two sources.** The Python
bridge cannot produce it any more: the conversion **claims** each id for the
object it first meets carrying it, and an object that turns up with an id
already claimed by another is renumbered past everything in the tree. The crate
refuses it at the door — checked on **deserialization**, which is the one point
every writer passes through, so a client, a host and a file all get the same
answer without any of them remembering to ask.

**What is deliberately not refused is one element placed twice.** That produces
a repeated id too, and refusing it would have settled a question that is open
and is not this one: `Group([(0, take), (4, take)])` is the arrangement's most
natural sentence for *this take, twice*, and what an id identifies in that case
has three candidate answers — forbid it, copy it, or have the intent name the
**placement** rather than the node. One of those three is "forbid", which is
exactly what a validation that refused every repeated id would have chosen, from
inside a check about a different failure.

So the line is drawn by **what the two nodes are**, not by the fact that they
repeat: identical nodes are *ambiguous but consistent* — the document says the
same thing twice, and which placement an intent means is the open question —
while different nodes are *incoherent*, since no answer to that question makes a
document well-formed in which one id names two different things. The message
says which two it found (`node id 2 names two different nodes, an aggregate
and a clang`), because the id alone does not tell an author where to look.

**One asymmetry, recorded rather than smoothed over.** The C ABI's
`clausters_document_open` answers with a null handle and has no channel for the
crate's message, while the wasm face raises it as an ordinary error. So the
Python client looks for the collision itself once the handle comes back null,
and only then — nothing is validated twice on the path where the document is
fine.

## A node carries a name, and an aggregate carries the restrictions its writer put on it

A session did not round-trip. A piece authored with named lanes and a track in
each reopened anonymous, with a level of nesting nobody wrote and the rolls gone
— and both halves were the format's rather than any client's, because what was
missing was somewhere to put them.

**The name is the server's rule, taken rather than invented.** A node gets an
optional `name`, and it is a *referenceable label, never a second identity* —
which is exactly what `/group_new`'s name already is on the wire: the id remains
what every intent addresses and every outcome reports, and the name is a second
way to refer to the same thing. A node is born named or stays anonymous, nothing
addresses by name, so an anonymous one is reachable exactly as before. The
alternative — keeping the label in each client — is what had been happening, and
it means a piece labelled in one writer opens unlabelled in the next.

**The track is the harder half, and the answer is that there is still one
aggregate kind.** A multitrack's track is *an aggregate with the restrictions of
a view*, and the
layer's own rule says the tree stays general — no lane, no vertical position, no
type per container — because a view is a projection and may decline what its
shape does not admit. But a writer that has such an aggregate has to get it back, or
the format silently promotes every track to a plain aggregate. So the **restriction
travels as opaque configuration**, through the same door a generator's code goes
through: `Body::Aggregate` gains a `config` the document carries and never reads, the
Python client writes `{"form": "track"}` into it, and the crate is not one line
wiser about what a track is.

That line is worth stating because it looks like a loophole and is not. Carrying
a payload is what this format already does with everything it cannot own; what
the rule forbids is the tree *acting* on view-ness — sorting by it, validating
against it, giving it a variant of its own. A reader that does not know the key
lays the set out as a set, which is precisely the behaviour an unknown widget
gets in the GUI protocol.

**What it does not fix**, said so the next reader does not assume it: the two
clients now have to agree on a string that no schema checks. That is the cost of
keeping it out of the model, and it is the same cost the GUI protocol pays for
`kind`. The alternative — a typed `view` field — would be checked, and would put a
view in the tree, which is the trade this layer decided in the other
direction on the day it was designed.

## The working copy leads, and it is the buffer the samples were loaded into

O8 says the working buffer leads while a session is open and that a take's pool
buffer is replaced whole once, on confirmation. That was not a preference: it
was derived from a measurement — a write cost the whole buffer (33.8 ms on a
five-minute take), so an editor that wrote through per gesture was unusable, and
a client-side working copy was the honest workaround. S18 removed the
measurement: a write is now flat in the samples.

**The rule survives the measurement that motivated it, and what dies is a
reading of it.** The server buffer *is* the working copy. Loading samples into
a pool buffer copies it — `/buffer_allocRead` reads a file and never touches it
again — so an edit that writes that buffer has already not written the source.
What the four-layer table protects is the user's own file, and the copy that
loading made is what protects it. There is therefore **no second take** while
one is edited, and **no confirmation step per edit**: what confirms a stroke is
the acknowledgement and the log entry, which is what the editor already does.

**Undo never needed the copy either**, and the crate had already said so.
`inverse_of` returns the *empty* write for `WriteSamples` — the samples are not
in the document — "which is why a destructive caller reads its own span before
writing", and the host does exactly that: the previous samples ride in the log
entry, span by span. A second take would have held the whole samples to
recover what a stroke covers.

**Where a temporary copy stays mandatory** is a property of how the samples are
held, not of what a write costs: samples reached **by reference to the user's
file** — mapped rather than loaded, which is the path shared-memory editing
opens. An edit there would write the user's file, which the four-layer rule
forbids outright, so it must write a `Temporary` copy first, and
`confirm`/`promote` are what settle it. That is the whole remaining job of the
`editing` field in the session format, and why it stays: a session that dies
mid-edit over mapped samples must reopen knowing what was undecided.

Stated as one line, because the distinction is easy to lose: **an edit writes
the copy the system already made, and makes a copy only when it has not made one
yet.**

## A redo reports what it applied, so it is the same shape as an undo

An undo hands back the intents it applied and the caller projects them onto
whatever it draws. A redo did not: it applied its steps to the document inside
the crate and answered only with what it *could not* perform, so a client had to
take the whole document and walk it against its own objects to find what moved.

That asymmetry cost three things, and the third is why it is worth a record.
It was **O(document) per step**, in a design whose whole point is that an edit
costs the edit. It was a **second implementation of what an edit means** —
reconciliation, on the one path that had no reason to need it. And it was the
cause of a defect that read as a dead button: only one of the two routes kept
the *drawn record* in step, so a redo moved the model and told the host to go on
drawing the clip where it had been, and the picture caught up one step late, on
the next undo.

So the log's redo now returns `redone` beside `remaining`: the intents it
applied, in order. A client projects them exactly as it projects an undo, and
the adopt-the-whole-document path is **deleted** rather than extended — which is
the opposite of what an earlier attempt at undo-inside-a-clip had to do, and the
reason that attempt was reverted.

`remaining` keeps its own job unchanged: the steps from the first one the crate
cannot perform onward, for the owner to re-run.

## A node id names the placement, and what may be placed twice is what a node references

`Group([(0, take), (4, take)])` is the arrangement's most natural way to write
*this take, twice*, and it silently mis-addressed every edit: the conversion
stamped the node id on the **element object**, so both placements wrote members
carrying one number, the crate applied an intent to the first match and the
editor's index kept the last. Two writes, two destinations, and the clip the
hand moved came back to where it was.

Three answers were on the table for months — forbid it, copy it, or have the
intent name the **placement** — with the third recorded as the faithful one and
the most expensive, "because a member has no stable identity in the document".
Read against what a multitrack *is*, the first two are not options: a clip is a
**window onto samples** and the identity is the samples, so forbidding the
sentence outlaws non-destructive editing's basic move, and copying quietly forks
what the author wrote as one thing.

**The third turned out to cost nothing, and that is the finding.** A `Place`
already names a node, and a node is already what a `Member` holds — the format
has been able to express two windows all along. What collapsed them was the
bridge. Moving the stamp to the **member handle**, which `Group.add` has always
returned and whose docstring already called it "the stable identity `remove` and
`move` take", makes each placement its own node with no change to the crate, the
wire, or the intent vocabulary. It was expensive against a model where a member
has no identity; that stopped being true the day the handle existed.

**What that leaves is the real question, and it is about samples rather than
addressing.** Two windows share samples only when the node *references* it. So
a **buffer** (two nodes, one source), a **generator** and a pattern-backed
**sequence** may be placed twice — two views of one take, two evaluations of one
function, which is the instance/function distinction the user's own exposition
named. An **event**, a **track** or a **group** carries its samples *inside* the
node, so a second placement is a second copy that diverges on the first edit;
that is refused with the distinction rather than made in silence.

What stays open is the **alias** — a node that says "my samples are that node's" —
which is what would let a container be placed twice and edited in one place, and
a placement's own **arguments**, for a function evaluated twice with different
parameters. Both need a placement to be a thing with an identity, which is what
this makes it.

## A clip is a window onto a segment of data, so its edges trim it

**Context.** A clip's take was fitted to whatever rectangle the clip had, so
shortening a clip squeezed its picture — while playback kept reading the buffer
from its first frame for as long as the event lasted. The picture said one
thing and the sound another, and what the picture said was *time stretch*, which
is a rendering nobody had asked for and which this project does not implement.

**Decision.** The multitrack model: a clip is a **window onto a segment of its
samples**, the memory-view idea. `SourceWindow` says where a placement's own
time zero reads (`start`), whether the window wraps (`loop`), and — as an
explicit opt-in — whether the picture is fitted instead (`fit`, the prop a time
stretch will set when there is one). **One timeline sample is one source
frame**: trimming hides frames rather than compressing them, and opening the
window again brings them back.

Everything the definition of a clip carries falls out of that one property:

- **The start grip is a trim**: the offset, the duration and the window's head
  advance together, so the samples stand still while the clip shows less of
  it.
- **The edges stop where the samples end**, unless the clip loops — where past
  the end is the beginning again and before frame zero is the tail of the
  iteration before, which is what stretching an edge means on a loop.
- **A split is two windows over one source**, and a **join** is the inverse; the
  frames neither half shows are still there, which is why a join can put back
  exactly what a split cut.

**Consequence.** A take is drawn a **run at a time**, one run per pass over the
samples: the wrap lives in the run list rather than in the coordinate maps, so
one affine renderer draws a looping clip, a plain one, and the part of a clip
that reaches past samples it does not loop — which stops there instead of
clamping into a flat line nobody recorded.

The window travels with the axis (`TimeSpace`) because it is the other half of
the same mapping: the container decides which part of the data its time covers,
and the element is told rather than working it out.

**On the client side a trim is one edit, not two.** Where a clip sits is its
placement's and what it reads is its element's, so a trim touches both — and a
gesture recorded as two log entries takes two undos to reverse, the first of
which leaves a clip showing frames it does not play. A parent's members carry
both (a member is a placement *and* the node it holds), so one `SetMembers`
states the result of the whole gesture.

**What the arrangement cannot express**, stated because the join meets it: an
element reading **several segments** — two different files, or two windows with
a gap between them, read as one thing. An element wraps one thing. Such a join
is refused by name rather than approximated, because approximating it silently
drops samples.

## The arrangement's primitives are named for what they are, not for what they wrap

**Problem.** Three of the arrangement's primitives carried names another part of
the project had already taken, and two of them had been taken by the very object
the element wraps. `clausters.form.Buffer` wrapped a `clausters.defs.Buffer`, so
the sentence describing it was circular and the two could not both be imported
into one script. `clausters.form.Event` wrapped a `clausters.seq.Event`, and the
editor had to alias one of them at every call site (`Event as FormEvent` beside
`Event as SeqEvent`) to keep them apart. `clausters.form.Group` was not the
server's `Group` at all — that one is scsynth's node-tree group, named by every
`/group_*` command and every reply — and prose about "a group" had to say which
one it meant every time.

Shadowing is the visible cost, but it is the smaller one. The larger is that a
name repeated across two layers stops carrying information: a reader who sees
`Buffer` learns nothing about whether they are holding samples or a placement
of it.

**Decision.** The three are renamed for what they are, and the rename reaches
every end of every wire in one move — the Python classes, the `Body` variants of
`clausters-document`, and the `kind` strings of the saved format:

| was | is | what it is |
|---|---|---|
| `Event` / `Body::Event` / `"event"` | `Clang` / `Body::Clang` / `"clang"` | parameters or actions that happen together, internally simultaneous |
| `Buffer` / `Body::Buffer` / `"buffer"` | `Vector` / `Body::Vector` / `"vector"` | a succession of data at constant rate |
| `Group` / `Body::Set` / `"set"` | `Aggregate` / `Body::Aggregate` / `"aggregate"` | the recursive container of placed members |

**Why these words.** `Vector` was already the crate's own gloss for the body
(*"a succession of data at constant rate: a vector"*), so it is adopted rather
than invented. `Aggregate` names the container without `Set`'s collision with
Python's builtin, and the arrangement's is the one that moves because the
server's `Group` is scsynth's and is what the protocol already calls that thing.
`Clang` is James Tenney's term, from *Meta+Hodos*: a **gestalt unit**, a
sound-configuration perceived as a single thing, which he derived from the
German *Klang*. That is precisely what this element is, and it is the one name
here that names the object rather than describing it.

**Two words it is not, and neither is an objection.** SuperCollider has
`Klang`/`Klank` UGens (banks of sines and resonators) — a different spelling, a
different layer, and Clausters ships neither, having declined to port scsynth's
UGen catalog wholesale. And `clang` is the C compiler this repo's build
instructions install for bindgen — a different domain entirely, never a type in
any namespace of ours. A word can belong to more than one domain; what it may
not do is name two things in the same one, which is the whole reason these three
moved.

**Consequences.** The saved format changed, and there is no compatibility
shim: a document written before this reads its three renamed bodies as
`Body::Unknown` and round-trips intact but is not understood. That is acceptable
pre-1.0 and would not have been after. The `grouping` field keeps its name, as
do `Sequence`, `Segments`, `Track`, `Generator`, and the `CONCRETE`/`LOGICAL`
kinds. `Vector.to_event()` and `Segments.to_events()` keep theirs too, because
what they return really is a `clausters.seq.Event`.

## An undo history belongs to an editing context, and the context is one pile

An undo stack belongs to the data, not to the view: two windows over one
composition must share a history, or stepping one of them reverts across the
other's edits and writes a state nobody was in. That much was never in question
— the crate placed its log beside the document for exactly that reason. What was
open is the shape one level up, once the requirement stopped being the
arrangement's alone: a client builds a structure of its own (a curve, a buffer, a
roll), edits it in a view and reads it back; and an application composes several
editable views whose history is the interleaving of what was done in each.

Two shapes answer that, and they are not equivalent.

**A pile per structure, plus a counter to merge them.** Each structure keeps its
own linearity, and a view holding several walks them interleaved by a
session-wide sequence number. It is the obvious generalization and it is the one
we rejected. A view that filters one shared order down to the structures *it*
shows is doing **selective undo**: inverting an entry that touched A and B while
a later entry over B still stands. That is precisely the failure the whole
mechanism exists to remove, reintroduced by the mechanism itself. A history is
one order or it is not a history.

**One pile per editing context**, which is what shipped. A `History` holds the
structures registered in it, one ordered list of entries over them, and one
cursor. An independent structure is a history with one structure in it; a
composed application is a history with several, and the interleaved order *is*
the list, with no counter and no merge; two views of one structure are two views
of one history. What decides what shares a history is which history a structure
was registered in — never which window is looking at it — so a structure belongs
to exactly one, and a history refuses an entry naming an identity it did not
mint.

Two consequences worth stating, because both were argued and neither is free:

- **The identity is minted by the history, not carried by the data.** The
  arrangement has node ids only because the client stamps them; a curve a script
  built has none, and inventing a stable one for it would be a second identity
  system for a value that lives as long as a window. The minted handle is also
  the read-back path: the identity that opened an editable view is the one its
  edited state is read out through. It is process-wide rather than per-history,
  because a per-history counter hands the second history's first structure the
  same number as the first's, and the refusal above would then pass on exactly
  the case it exists to catch.
- **An entry's payload is opaque.** One pile over several domains cannot hold
  any domain's type, so a payload is the same JSON the crate already carries a
  leaf's configuration in, and each leg names its structure so a caller can route
  it. The price is that an edit whose bulk follows the audio is held as JSON;
  the ABI boundary already pays that, and it is what buys one pile instead of a
  vocabulary the pile has to know.

## A shared region is a picture of a join, not a replacement for it

The server copies a buffer's samples into a shared-memory region when a peer
can map one, so an editor draws a take with no message at all. A **join**
(`/buffer_stitch`) has no samples of its own to copy, so the copy path read it
sample by sample and installed the flattened result — and that install reached
the engine and the mirror as well as the region, which quietly undid the whole
of what a join is: the sources stopped being named (`/buffer_parts` answered
"not a join"), the memory a join exists not to duplicate was duplicated, and
the reader lost the run it reads a cut by. It was invisible because the
flattened copy *sounds right*: it is the same samples.

So the two are separated. The region gets the samples — a peer wants a picture
of the cut and draws it like any other take — and the server keeps the join.
What makes that safe is a rule that was already there: **a join is read, never
written**, and it is replaced rather than edited, so the picture cannot go
stale under the peer without the replacement it would be drawn from arriving
too.

The general form, worth stating because sharing will reach other shapes: what
is published for a peer to *look at* is a rendering, and what the server keeps
is the thing itself. A publication that replaces its subject is a bug however
equal the two look from outside.

## An application owns a window set, and an editor owns one structure

An editor used to own everything global about a session on screen — the host,
the window, the widget-id pool, the acknowledgement, the undo walk — while what
several views actually share (the history, the version, the views to tell) sat
one level down, in the editing context the *data* owns. Three things followed: a
widget id was a lease rather than an identity, everything global was written
once per language, and there was no layer that meant "an application", so a
bundle of views that is not the multitrack had nowhere to be built.

So the two swapped places. An **application** (`Application`, in both clients)
owns the window set: the host and how it is resolved, the widget-id space, the
socket drain and the wait and close surface. An **editor** is one structure
bound to a domain and a view, and owns nothing global.

Two things stayed where they were, and the reasons are what a later pass would
otherwise undo. The **acknowledgement** is one view's end of the conversation:
the staleness floor rises when the version moved and no event of *this* view
moved it, so two windows sharing a floor would each silence the other's check.
And **screen state** — selection, zoom, which layer the hand is on — is the
host's by the four-layer rule and each window's; what a client keeps is a
read-back value, keyed by the object **weakly**, never by its address: CPython
reuses an address the moment an object is freed (196 times out of 200 in a
straight loop), so a table keyed by `id()` hands its state to whatever lands
there next. The undo order is neither the editor's nor the application's; it is
the editing context's (below).

## One undo order, held by the applications crate's editing context

A piece and a take edited beside it, or two windows over one take, have to walk
one history. The history sat in each client's editing context and in the
standalone host's own log, while the multitrack editor handed its entries back
to whoever kept them — the chaining around one pile written three times.

So `clausters_apps::editing::Editing` holds the history, the version and its
**members**, and no application holds a history of its own: an editor is
opened *in* a context, and one opened alone is a context of one. The context
owns the editors behind one handle; two handles referring to each other would
have left the turn → record → step chaining in every endpoint, and a borrow
across handles that wasm cannot keep. A member declares a **key** — a take by
its buffer, a piece by the piece — and a second member with the same key is the
same structure. Structures the crate does not apply (a client's curve, its
notes, a score, the host's tree) join as **external members** whose legs come
back to be applied.

A turn records the entry and moves the version. A step hands each leg to the
members holding its structure and, when nothing could apply it, puts the cursor
back and says why — a step over an entry nobody holds would otherwise lose that
edit from the order. A take's step comes back as its writes rather than as
steps, because the transport bound a write is chunked by belongs to the server
the take is on. And the C door runs a verb once across its sizing and filling
calls: a history is not copied for a sizing pass the way an editor is.

## A track's contents are a lane, not a playlist

The field's structure for a track's contents is the **playlist**: an ordered
list of regions, several per track, one of them played — which is what takes,
comping and alternate versions are. The structure
is right and the name is not: in ordinary use a playlist is a list of songs, a
word that has to be decoded before it means anything here, which is exactly what
this project's naming rules refuse.

So the structure is the field's and the name is ours, **`Lane`**: a track holds
several lanes, and a lane is an ordered list of regions. A track with three lanes
draws as three rows, so the model's word and the view's word are one word about
one thing. And it is the **lane** shape rather than takes inside the item: takes
inside an item answer *an alternative* and do not scale to *assembling a
composite*, which is what comping is, so a model built on them ends up growing
lanes beside them and keeping both. The cost, stated when it was decided: `lane` also named a channel row inside a
multichannel clip body in the host, and that sense is the one renamed to
`channel`.

## The multitrack is placed in seconds, and a tempo map is a structure it holds

The original error was measuring **all** time on a base of beats. The document
placed every region, fade, curve point, marker and span in beats, so the piece's
tempo map was the axis of everything in it: every client crossed a position to
frames through the map, an edit of the tempo moved every box, and each plan,
projection and editor had to be handed a `default_bpm` for a piece that stated
none. That is a sequencer's model applied to a multitrack, whose material —
recordings — is measured in physical time.

**Everything a multitrack places is in seconds**, the way the server and the
clients already measure (`timebase::Second`). A position crosses to frames by the
rate alone, so the instance plan, the props, the intake, the playback and the
editors take no tempo, and a tempo edit redraws a ruler and moves nothing.

**That does not stop a document holding structures organized by meter and
tempo.** The tempo and meter maps stay in the document and are saved with it,
stated at beats: they are a structure the document holds, read by a ruler
drawing beats and bars and by a snap to them, rather than its axis. A region
whose contents are in beats keeps them — placed in seconds, the way a child
timeline is placed in its parent — and which map converts them is left open
until something plays such a region. *(Dissolved the same day: no multitrack region
holds beats. The composite region that suggested one is the `form` tree left
inside the multitrack document, and it is filed for removal. Removed
2026-10-07, with the window onto a node of the general document: a region is a
window onto a source, and the type says so.)*

**One unit for tempo.** `TempoClock` and `TempoMap` were in beats per second and
the document in beats per minute, divided by 60 wherever the two met. Every
tempo is now beats per second, the document's included; beats per minute is
presentation.

**Seconds cross to samples by one rule** (found the day it landed, when boxes
that met on a sample stopped meeting). A position lands on a whole sample through
the core's rounding, and a length is the difference of its two ends, each
crossed (`tempoclock::secs_to_samples_over`); where two boxes meet is asked in
samples. A length crossed on its own and an end crossed as a sum disagree in the
last bit, and that bit is a gap. Integer ticks (a superclock dividing the second
finely enough for every common rate) were weighed and not taken: seconds are what the server measures in, and the units stay
readable; the rule is what makes them unambiguous.

**An old file is migrated once, in Rust.** Format 3 keeps the field names and
changes what their numbers mean, which is exactly the case the format counter
exists for. `session::migrate` converts a format-2 file through the tempo map it
saved (a length being the difference of two converted positions, a region's own
curve measured from the region's start), and both clients' `Session.read` and
the GUI host call it, so an old session opens the same everywhere.

## A source at another rate is resampled as it plays, and one ratio says so everywhere

A multitrack is placed in **seconds** and drawn in the session's **samples**,
while the samples behind a box are counted in the **source's own frames**. Those
are the same number only while the source was written at the rate the session
runs at, and until now everything assumed they always were: the reader added the
transport's frames to the window's start, the projection crossed the window's
start with the *view's* rate, the picture read the source frame for sample, and
the edge a hand pulls compared a frame count against a length in session
samples. A 44.1 kHz take in a 48 kHz session was therefore drawn **8.8% longer
than its samples**, its edge stopped 8.8% short of them, and it played 8.8%
sharp from the wrong frame.

**The decision, the field's and the user's: nothing is converted on the way in.**
A file keeps the rate it was written at, the buffer keeps it (`/buffer_read`
always has, as scsynth does), and the **reader resamples as it plays** — in real
time, or in a render, through the same nodes. That is what `PlayBuf(buf,
BufRateScale(buf) * rate)` has always meant here, and the multitrack's own
reader was the one player not spelling it.

**One ratio, three consumers.** How many frames of its source one sample of a
box is:

- **The reader that sounds** (`clausters_core::graphs::mixer::reader_def`) crosses its
  phase by `BufRateScale(buf) * rate` and its window's start by
  `BufSampleRate(buf)`. Both come off the buffer, so the audio path needs
  nothing said by a client: what travels is the region's `playrate`, the half of
  the reading speed that is a decision rather than a fact about the samples.
  `mixer::START` is therefore in the source's **seconds**, not in frames — a
  plan that crossed it would need every source's rate to state a number the
  server already has.
- **The picture** (`SourceWindow::rate`) maps a box's local time to source
  frames by the same ratio, so what is drawn is as long as what is played.
- **The edge a hand pulls** (`structures::boxes::Contents::rate`) converts the
  frames behind a box into the box's own units before it stops there.

The two clients hand the ratio's other half over in the source table they
already keep (`{buffer, channels, frames, rate}`), and the projection turns it
into the `rates` prop — flat `box rate` pairs, a name list like `loops`, and for
the same reason: it follows from the source and the region, so a hand cannot
edit it and a report carrying it would hand back a number the widget was told.
A box not named reads one frame per sample.

**Zoomed to the sample, the dots are what the engine produces.** A resampled box
reads *between* its source's frames, so drawing the source's frames where they
fall would draw samples nothing plays. The drawing steps the placement's own
grid instead and reads each point the way the reader does — and "the way the
reader does" is a shared function, `resample::Interpolator::played`, which both
`BufRd`/`PlayBuf` and the drawing call: **linear**, because a reader answers in
one multiply-add per sample. The band-limited reconstruction stays where it was,
as the `signal` layer drawn *through* the dots, and where the two visibly part,
that is the resampling error — a true thing to be able to see, and the reason
the two readings are two functions with different names rather than one anybody
could reach for by accident.

**A join takes parts at any rate, by the same rule.** It used to refuse them
(`a join is not a resampler`), and the reason that refusal looked necessary is
that a join seems like a conversion. It is not: a stitched buffer **owns no
samples**, so there is nothing to convert into. Each part carries the ratio its
source's rate makes with the join's and is read through it -- two frames and the
line between them, per sample, for the parts that need it -- which is the same
reading a box over a take at another rate already gets, one level up. A part at
the join's own rate keeps the indexed load it always had, behind a comparison
made once when the stitch is built.

So the ratio never travels: the server takes it off the buffers, as it does for
a reader, and what the command states is how many frames **of the join** a part
fills. That is the one meaning that changes -- a part used to state what it read
of its source, and the two are the same count only at one rate. The picture
follows the same shape: `segments` gained the ratio per span, so a join is drawn
from the takes it is spans of whatever rates they are.

**An audio editor's list reads takes at any rate, by the same rule**
(2026-10-17). The parts arithmetic (`clausters_document::parts`) counted every
part at the list's rate, and so a block copied from a file at another rate
was refused when pasted. Each part now fills the list by the ratio of its
take's rate to the list's, computed by `parts::contributed`, the one function
the stitch also counts with, so the editor's arithmetic and what the server
stitches cannot disagree. A pasted block is written at its own rate and read
at the ratio; nothing is converted on the way in. A span that starts or ends
inside a part at another rate is cut at the nearest frame of its take. A mix
stays one rate: a sum is taken sample for sample, and fitting one block to
the other's rate would be a resampling nobody asked for, so it is refused
with that reason.

What a join is still not is a **converter**: nothing is written out at the
join's rate, so a mixed-rate join costs the reading and not memory. Wanting the
samples themselves converted is rendering them, which is a different verb and
does not exist yet.

**Undo and redo do not change any of this, and that is what settles the
storage.** A join is built once and its samples are its parts'; a take buffer is
freed by nobody on an undo (the reconciliation frees only the curve tables), and
a source the multitrack stops naming is still a source -- the rule that keeps a
redo finding what it left. So the whole history is walked with no conversion
repeated and nothing written to disk, and a join reaches disk only when a save
promotes its lifetime, like any other minted source. The cost that leaves is
**memory**: the takes a history can still reach are held for as long as it can
reach them, and giving them back is tied to discarding history rather than to
the document. That is written down as open in `crates/clausters-document/PLAN.md`
rather than solved here.

## The audio editor's history holds takes, never samples, and its save writes the user's file

*(Decided with the user, 2026-09-22.)* An audio editor edits a take as a **list
of parts** over takes that are never written once a history entry names them: a
cut is a new list, and a paste, a mix or a pencil stroke writes a new take the
size of the span it touches and splices it in. The alternative every editor
starts from -- write the buffer in place and keep what a stroke replaced as the
inverse -- puts samples in the history, and editing a long file is then a
history the size of the edits. Here an entry is two lists and the names of the
takes they read, so an undo costs the list; the takes are given back by
reachability (the document, the history, the clipboard) and, past a resident
budget, written to a scratch directory and read back when a step needs them.

The earlier decision that a copy-on-write per block would rewrite a megabyte
for a fifty-sample stroke, and would have to be flattened to be heard, no longer
held: a take the size of the span is not a block, and the server plays a join
as it is.

**Its save writes over what the take was opened from** -- a file, or a server
buffer. That is the one place the program writes a file the user brought, and it
is deliberate: in an audio editor saving *is* the user's act on the user's file,
and the rule that no file is ever overwritten protects that file from everything
the program does on its own -- an edit, a render, a spill -- not from the save
the user asked for. A save-as writes another file or another buffer instead,
which a later save then writes over. A buffer is rewritten whole at the take's
length, so whatever reads it hears the edit from then on; saving into one that
is sounding is heard as a glitch, and that is the user's to avoid rather than
the editor's to refuse. What makes a save into the opened buffer safe for the
history is that the editor never edits it: it opens a **private copy**, and the
history names only that and the takes the edits made.

The audio editor and the multitrack editor are **separate applications**, with
different purposes: the multitrack edits non-destructively and opens no editor
over what a box holds, and the audio editor has a history of its own. What makes
an application coherent -- its rules of use -- is the application's; what the
crate implements is what each can edit.

## The round-trip rule is annulled: the applications hold the structures

The document crate was bound with a rule: the clients **round-trip the
format** and do not hold handles into a Rust object graph -- one function
across the ABI instead of an accessor per field of a tree. It was decided for
the document's general tree, against the surface an accessor handle costs,
and it was relaxed once already, for cost: a document handle with the same
three verbs the by-value binding had.

**It does not hold for the structures an editor edits in place.** A notes
editor edits the very `EventSequence` a script names, so the sequence became a
handle, and its events and curves then became live objects over it with an
identity map: an object read twice is one object, a read asks the
structure, and a write goes through the structure's vocabulary and, when it
has one, its history. That broke the rule, and nothing said so. The multitrack
follows: a script and a window over one multitrack are two holders of
one tree, not a tree and a copy that has to be written back after every turn.

The reasons are the editor's, not the ABI's. A copy has to be reconciled after
every gesture, and a script's change to it is no turn the window sees -- not
redrawn, not undone by the window's Ctrl+Z. A copy also has to carry the
document's ids into the client's surface, which is how a script came to build a
`Track(id=1)` and look a region up by number. With one tree, the ids stay the
crate's and the objects stand for the structures.

**So the rule is annulled, not relaxed.** It was written for a design in which
a client held the document and the crate was a function it handed the document
to -- apply an intent, answer the new document and the outcome. The
applications changed that design: the editors, the editing context with its
history, and the playback are the shared crate's (`clausters-apps`), and they
hold the structures they edit. A client is then one more holder of a structure
an application holds, and a handle is simply what holding it is; the rule has
nothing left to govern. It is also what makes the standalone host the same
program: it runs the same editors over the same structures with no language
attached, where a design that kept the document in each client would have
had a third copy to keep in step.

What still crosses by value does so because it is **data**, not because a rule
asks for it: a whole multitrack handed to `domain_edit` as JSON, a session file,
and the values a structure is made of -- a fade, a tempo entry, a region's
content.

## A timeline renders to a sequence and holds none

A `Timeline` is a client abstraction: entries placed in beats, some of them
code -- a pattern, a routine -- whose output exists only once it runs. Its
relation to the server is one direction: `render_events` turns it into an
`EventSequence`, the structure the server shares, with what the code yields
rendered as events, and that sequence plays on a transport. Locate, loop and
stop are then the transport's.

The other direction was built once and taken out (2026-10-03): an edited
sequence placed back in a timeline as an entry. To play it there, the
timeline's client-side tree had to place a sequence's beats on a client clock,
re-read it on every edit, and measure it through seconds -- a transport's
position done a second time, outside the transport -- and it still played none
of the sequence's curves, which sound only on the sequence's lane. A proposal
in the same family, a timeline splitting its items between a lane (the data)
and the client's plan (the code), was dropped for the same reason. Nothing that
a transport plays better is a timeline's entry.

What the attempt surfaced is kept on its own merits: an event played from the
client had no way to carry automation. That is solved in the events, so that
whatever plays them -- a pattern, a routine, a timeline -- plays their curves,
not by putting a sequence back in a timeline.

## A key names a verb, and a verb nobody performs is the application's

*(2026-10-04, with the user.)* The keys were `match` arms inside the elements
that perform them and inside each front's window handler, so the same key could
not mean two things in two applications over one widget, a user could not
change one, and the two fronts drifted (the browser's space bar once never
reached the window's transport). They are now one table per host, `verb =
chord(s)`, set like the theme: defaults, `[gui.keys]`, `--keys <file>`,
`/gui_keys`. The user's reason for a **file** first is that an application here
may have no chrome at all -- no bar, no menu -- so the keys are its only way in.

Two calls in it are not obvious. **The table holds any name, not only the
host's verbs**: a name the host does not perform is reported to the window's
owner as the bare verb, which is the shape `undo` and `save` already had -- so
those stopped being special cases and became the application verbs the table
ships bound, and a program with no chrome gets a command by naming it. And **a
key bound to a verb the window's bar names reports that entry's pick** rather
than the bare verb -- the desktop rule that an accelerator and its entry are one
command -- so a program with a bar answers one message whichever way the
command came, and a disabled entry's key does nothing. The host's own verbs go
first (focused element, element under the pointer, window), so an Edit > Copy
entry does not take Ctrl+C away from a roll that performs it; only what nobody
here performed reaches the owner.

**`Ctrl` is the platform's command key**: Command on a Mac, natively and in a
page, for every gesture the host qualifies with Ctrl and not only the keys --
the reading a desktop toolkit gives a portable chord there -- so one table is
right on both platforms instead of each user rewriting it. The key left over
(Control on a Mac, the logo key elsewhere) has no name in the host, and a key
pressed with it reaches nothing rather than arriving as a bare letter.

What stays outside the table: the focused element reads the raw key before the
table is consulted, so a field's typing, a list's arrows and a control's Space
are the platform's convention and cannot be rebound, and Tab and Escape are
refused.

## A box of notes is a clip over a bus its voices write

A track's fader, its gain automation, its mute and its meter did not reach the
notes of a box on it (the user, 2026-10-06): the notes of every box played on
one event lane and each voice wrote the hardware through its own `out`, past
the strips. The rule decided is the user's — **what a track produces is what
its strip shapes, whether a box reads samples or plays notes** — and a box of
notes is therefore a source of sound *inside* its track, as a box of samples
is.

**The voices are not members of the clip.** The obvious shape — the note as a
slot of its box's graph — is not available: a slot's members are fixed by its
def, and what plays a note is whatever its events name. So the clip is the
strip over a **bus** (`clausters_core::graphs::mixer::voices_graph`), the bus is the
client's to allocate, and a voice is told it as its `out`: the control an
event's `out` key already sets, which makes it a convention a def either
follows or not rather than a new one. A def without the control sounds where
it was written to, and that limit is stated rather than worked around —
capturing whatever a group writes on the hardware's buses would catch
everything else that writes them.

**One lane, and a group before the multitrack.** The lane stays one per
multitrack, since what makes a voice its box's is the bus and not where it is
made. But a voice has to have written its bus by the block the clip reads it,
so the notes are made in a group before the multitrack's graph, inside the
transport's group and outside the tracks': they read the transport, and a stop
releases them rather than freezing them mid-release. The release itself is
then heard only as far as the stopped track lets it, which is what a take
does.

**Which boxes play notes is said by the notes.** The document names a source
and never what is behind it, so the node plan cannot know a box is over a
sequence. Rather than a new argument through every door — two clients and the
host — the playback plans a clip for each box its placed notes name, against
the multitrack the last sync was of (`nodes::plan_voiced`). Nothing crossed a
binding.

**Mute moved to the strip.** A silenced box's notes used to be left out of the
lane; they are now placed and sound into a muted strip, because that is what
a mute is for a take — a control of the fader, lagged, automatable, and one a
note that began under it comes back from. The cost is that a muted track
still runs its voices. A MIDI message and a command are still left out of a
silenced box: no strip reaches them.

**Two things in the server made the built-in `default` usable for it.** It
wrote buses 0 and 1 as constants, so an event's `out` did nothing on it; it
has an `out` control now. And its second channel is `out + 1`, a bus index a
UGen computes, which the bus analysis read as *dynamic* — a barrier the
auto-sort cannot cross, in every graph that holds such a voice. The analysis
now evaluates arithmetic over controls and constants (`osc::graph`), so the
index is static and a `/node_set` on the control re-sorts as for a bare one.
The barrier had already cost something on the way: a clip's reader that
computed `out + chan`, as the audio editor's does, put a track's meters before
the strip they read, so the fix for a stereo take's two sides hands the reader
both channels of its bus as two controls instead. That holds whichever way
the analysis reads arithmetic, and it stayed.

## A grid is a length in beats, and a beat read back is settled on its line

*(2026-10-08.)* Quantize did nothing in the notes editor or the multitrack: a
view snapped to a `snap` in its own units, and no application set one. The
grid that was missing is a musical one, and a musical grid is a length in
**beats** — a sixteenth is a quarter of a beat wherever it falls — while the
views measure samples, and a tempo map may change along the axis. So the
grid travels as beats (the axis' `grid` prop) and the host resolves it
through the axis' own tempo map (`BeatGrid::snap_secs`, whose steps are
counted from the start of each bar, so a step a bar does not hold a whole
number of starts again at the next one): a line is a beat
wherever the tempo puts it, which is where the beat ruler draws it. A grid in
samples would have been right only where the tempo never moves.

**What a quantize leaves is the document's**, as an edited take is the audio
editor's: the notes are written back into the sequence, and the file saved
from it holds them quantized. A raw performance stays raw until somebody
quantizes it; a quantized one stays quantized. Only the grid is the window's
— a presentation choice, like its zoom, which changes nothing by being set.

**Snapping to the grid is a switch, and the quantize does not read it.** A
grid used for every placement takes the hand's freedom away: a note could no
longer be put a little ahead of the beat. So the axis carries `grid_snap`
beside `grid`, on by default — a hand lands on the grid while it is on, where
it puts things while it is off — and the quantize moves onto the grid either
way, because moving onto the grid is all a quantize is. The switch is a verb
of the window (`snap`, G, the View menu) and a property of both clients'
editors.

**A beat read back through seconds is settled on the line it was meant
for.** The view places in samples, so a note quantized to beat 3 comes back
as `3.0000000000000004` wherever the map is not trivial, and a document
would store that. `TempoMap::settle_beat` returns a beat within a billionth
of a beat of a line of a 960-per-beat grid as that line exactly, and any
other beat as it is: 960 is divided by every common division of a beat
(halves, thirds, quarters, fifths, sixths, eighths and their powers), so a
quantized note lands exactly and a note played off the grid is not moved by
the trip. The notes axis applies it to every beat it reads back.

## A voice is notes and their joins, realized by each destination

*Decided with the user, 2026-10-10.* sclang has `Pmono` and `PmonoArtic`, and
sc3 merged them into one pattern with a flag; its events carried `server` and
`node_id`, the state of a sounding server, and no curves. `pvoice` keeps the
merge (the flag is `artic`) and changes what the events are: **every event is
a note**, and what the voice adds is the **articulation** between consecutive
notes, which the note's `legato` says. The framing is the user's, from the
spoken voice: an articulation is how distinct notes relate (legato, a tie, a
slur), an inflection a variation inside one note (its `expression`). A change
of note is an articulation in every abstraction, MPE included, where a note
keeps its note-on and only its bend moves.

So the datum is one and each destination realizes it. On the server the core's
event render reads two keys a voice writes as it plays: a note that `continues`
a node sets that node instead of starting a synth, and a `held` note schedules
no release -- one synth across the joined notes, as `Pmono` has it, by one rule
for both clients (`clausters_core::events::event::render::synth`). On MIDI the joined
notes simply overlap. Rendered into an `EventSequence`, the recorder hands each
note an index as its node, so the next note's `continues` names it; those joins
go to `clausters_core::events::event::notation::articulation`, which says which are
ties (one pitch held) and which runs are slurs, and the render writes both: the
`tie` key and a slur spanner over event ids in the sequence's notation. The
sequence keeps the `legato` too -- both shapes, as the user asked.

A voice reads **one note ahead**, to know whether the note it is about to
yield goes on into the next. The cost is that the next note's keys are read
with the incoming value of this one, so a `pkey` inside a voice sees the event
before; no pattern of the library depends on that, and knowing the join at the
moment a note starts is what lets the server never re-attack a joined note.

## A take's tail is the caller's, and there is none by default

*Decided with the user, 2026-10-10.* The `render` verb grew a `tail` on
2026-09-27 -- seconds a bounce goes on past its last event, so the last note's
release is rendered -- with a default of one second, and `Session.render` was
left without one, on the reading that a session's score is "written" and says
its own length. That reading did not hold: a session's score is what was played
into it, a pattern's gates included, and the same cut release reached the
patterns example through the method the verb had been fixed for. So both have
the same `tail`, closed by one rule (`close_score` on the offline interface of
each client), and **its default is 0**: how long a take should ring is not
something the client can know, so an unstated length is clearer than a second
nobody asked for. A take ends on its last event unless the caller says
otherwise; the examples that want a release heard ask for one.

## Audio preview owns the insert id and dry bus (2026-10-16)

A GraphDef slot is a group whose member ids are private. `EnvGen` with done
action 1 pauses its own synth, and `/node_run` on the containing group cannot
resume that member. The audio playback therefore allocates each file's dry
bus and inserts an ordinary caller-owned synth inside the auto-sorted play
group. Reader and pass ports name that same bus. This keeps the ramp and
pause sample-driven in one node, without client timers or new commands.

The processed picture is a scratch buffer read through `preview_buffer` on
the existing signal body. It is superposed after the original picture and
never becomes an edit or copy source. The existing plural-buffer loader and
summary walk serve both sources. A resumed effect retains its frozen state;
transport-addressed gain immediately follows the current position. A chain
reorder rebuilds the affected suffix with its saved ports and fresh state,
since an auto-sorted group refuses manual node moves.

*2026-10-23:* the gain envelope's preview was removed with the takes'
move onto files, and its curve is heard once it is applied
(`crates/clausters-apps/PLAN.md`, the turn to disk's eighth decision). What
is above about the insert's id and bus holds for an effect heard live, if
one is added.

## An application's dialogs are one mechanism, and a new file is the client's to open (2026-10-16)

The score editor's dialogs -- forms on the pages of a stack the window holds
from the start, opened by correcting the stack's index -- were its own module,
and the audio editor needed the same thing for two forms: a new file's shape
and a save-as path. Rather than a second copy, the mechanism moved to
`clausters_apps::forms`, generic over what a form is (`forms::Spec`: its
prefix, page, title and fields), and both editors describe their forms to it.

The new-file form does not open the file itself. A window's holder decides
what a window is (a client opens an editor, a standalone host its own), so its
`OK` answers the shape as the outcome's `newFile` and the client opens
`edit(SoundFile.empty(...))` beside the window. A file not written yet is a
save target with no path: the window's save opens the save-as form, and a
script's `save()` refuses without a path rather than guessing one.

## A take bounds its axis, and an audio editor plays on its own transport (2026-10-17)

Two behaviors of the audio editor had drifted from what it was. Since the
gain envelope joined the take's pane, the curve made the pane's navigation
group look like an authoring surface (`roll_grid` reads any member with
authored content), so a two-second take zoomed out to sixteen seconds -- the
empty grid of a roll. A view of stored samples now **bounds** its group
(`OnAxis::bounds_axis`): the group navigates the take's extent, with no
headroom and no grid, and the other members are read on that axis without
lengthening it. Headroom stays where a group has no take.

And the audio editors of a server shared one playback, so playing one window
moved the play cursor and the meter of every other. A window is one object,
and a shared cursor is for views of one object, so each editor now has a
playback of its own (one transport, one meter); the crate's playback still
holds several files with one sounding, for an editor that holds several.

Both rules, and the others the applications keep, are written in
`docs/app-behavior.md`, which a change to an application is checked against.

## The files an audio editor adds walk orders of their own (2026-10-17)

An audio editor holds several files, and the user decided that undo is per
file. That meets the editing context's rule that every window in it walks one
order: two windows over one take share an undo, and a multitrack and the take
of one of its regions do too. Both hold. The file an editor was opened over
is a structure of the context like any other, and its edits stay in the
context's order, which every window over that take shares. A file the editor
adds, opened beside it or made empty, is reachable from that window alone,
so it walks a `History` of its own, held by the context and swapped in while
that file is in focus. No new history type was made; the existing one is
instantiated per added file.

A step therefore names whose order it walks. A window's undo and its menu
state name the window's member (`step` and `state` with `member`), and the
member's file in focus picks the order; a step that names no member walks the
context's. A turn of a member selects its own, so a key pressed in the window
needs nothing more. Closing the opened file while others stay forgets its
structure in the context's order (unless another window still holds it), so
an undo there never reaches a file that is gone.

The rest of what a file keeps (parts, gain curve, cursor, selection, layers,
loop switch, unsaved changes) is the application's state for that file, parked
in Rust while another is in focus. All files share the editor's one playback
and transport: a running pass continues while another file is viewed;
stopped, a switch locates it to the incoming file's cursor.

## Audio component ids belong to the window binding

*2026-10-18.* A file switch changes which contents an audio window observes.
Naming its components by the focused structure gave the next picture new ids,
while focus corrections had already been calculated against the previous
picture. Sending those corrections after publication addressed widgets that
were gone. A real-window run exposed this as `no such widget`; a fake host
without the real allocator could not exercise that lifetime.

Audio components now use the drawing instance's allocator identity, through
`Application`'s internal view-id helper. Separate windows retain separate
component names even when they observe one structure. Switching files keeps
the window's component ids and rebinds their data; the editing context's
version rejects a gesture from the old file. The host's existing named-id
retention and renderer reconciliation remain the mechanisms underneath.
Preview corrections follow publication, and only composed lanes receive
cursor corrections. History and sample resources remain attached to the
file's stable object identity, independent of the display buffer.

## Application resource ids include a connection incarnation

*2026-10-18.* Buffer numbers are local to a running endpoint. A restarted
server can allocate the same number again, and two connections can name
unrelated buffers with the same number. An audio editor's source retention
and clipboard replacement must not free a replacement server's buffer.

The application resource service uses a connection identity, an allocator
incarnation and the local buffer id. Both language adapters assign a random
connection token and advance the incarnation when attachment replaces the
allocator. An old editor refuses work; invalidation forgets its leases without
sending frees. The clipboard's existing per-server slot carries that same
incarnation when replacing its copied buffer. Connections are treated as
separate until a later exchange contract explicitly establishes compatibility.
This requires no new server command or ABI symbol and keeps server detection
at the connection adapter. Publication, cancellation and stale in-flight
completions remain responsibilities of the operation coordinator.

The existing history engine continues to walk whole entries. Application
object membership selects an order, and endpoint-aware byte accounting is an
input to trimming; neither an editor class nor a window decides which subset
of an entry can be undone. Source ownership lives in the resource service,
with independent roots, rather than treating a history release as permission
to free a buffer immediately.

## Audio clipboard publications are leases, not undo sources

An audio editor copies a potentially large range on the server. Moving its samples through the client and host would add two bulk transfers; naming only a buffer number instead lets another server or a recycled id be mistaken for the copy. A source window also cannot own a copy that must survive its close. The application exchange therefore owns an immutable publication scoped by connection incarnation and publication identity, using the common resource service for clipboard and pending-reader roots. A paste copies into destination-owned samples, whose ordinary history may spill to disk or OPFS. Replacing the publication releases it after its readers finish and cannot release a destination's undo sources.

Copy is published after server completion; Cut records removal only after publication and a matching original-target checkpoint. The checkpoint crosses language adapters as opaque serialized text, avoiding numeric normalization of its contents by JavaScript. General operation scheduling and failure rollback remain separate work. Server-backed copies across connections are explicitly refused rather than silently transferring samples or trusting matching endpoint addresses. Channel conversions and resampling likewise require explicit domain operations; insertion preserves a source rate through the existing parts ratio, while mixing requires matching rates. *(Superseded in part 2026-10-28: a paste of another width now goes by a rule decided with the user, duplicating a mono block, mixing into a mono take and laying channels in one by one otherwise, through `clausters_core::dsp::channel_matrix`. Resampling is still never implicit.)*

The host mirrors typed publication as text and remembers the observed platform value. An unchanged mirror preserves the typed payload; newly observed external text is always text, including text that resembles clipboard JSON. Remote publication ownership is reconciled on the next application clipboard action rather than by background polling. This can retain one unused publication per endpoint until the next action or endpoint disposal; a pending reader can additionally retain a replaced publication until completion. A browser host uses the same policy without acquiring platform clipboard access.

## An audio action is a run of effects and awaits in the shared core (2026-10-21)

*Revised 2026-10-25 ("A member's run is driven in its application's
process, and JSON is spoken only at a client's door"): the run, its order
and its unwinding stand; the JSON vocabulary its two clients needed does
not, since no client runs it any more.*

Each client used to decide what an audio editor's action led to: which
playback verb follows a focus change, when the meter is read, when a copy is
published and its cut committed, when freed takes are released. The two
clients drifted in exactly those places, and a fix in one (the meter read
before the playback was told the file viewed) had to be made twice.

The order now lives in one coordinator per audio member
(`clausters_apps::editing::audio_session`), which owns that member's
playback. A trait the clients implement would have put the order back in
each binding's callback plumbing, and Python answers synchronously while a
page cannot: so an action is a **run** that answers its effects in order and
stops on an **await** for what only the client can do (steps on the server,
whether the transport rolls, a file read, an operation's batch, a history
step, a clipboard publication), resumed with the result. A failed await
unwinds through the cleanups and handlers the run passed, as an exception
would, and the client raises what failed, so a client never decides what a
failure means.

The order is Python's, because Python was the reference. Two consequences
for the web client follow from keeping it. The effects a run decided before
its first await are carried out at once, so what the page owes synchronously
(whether the take changed, a refusal's reason, the layers it shows) is there
when a setter returns; the rest waits in the page's queued work. And work a
run's await sets off (the restore a history step needs, the store a release
asks for) is carried out inside that await, before the run resumes, where
queueing it behind the run would answer the window before the take it reads
was stitched. A trace both client suites replay against
`audio-trace-vectors.json` is what keeps the two from drifting again.

## An application's takes live on disk, and the server holds audio functions (2026-10-22)

*Decided 2026-10-22 by the user, after successive pastes of a long selection
in the audio editor failed natively with `no reply to /buffer_stitch`.* The
editor read each file whole into a pool buffer, copied a selection in the
server's memory, and, with a shared segment, copied every new join whole into
a region a peer maps. An edit cost a pass over the take and memory grew with
the history, so a take of hours was out of reach whatever each step was made
to cost.

**Pool buffers are finite and short**: a sampler's samples, an oscillator's
table, a stroke being drawn. **An application's takes are files**, of any
length their format admits (W64, RF64), and are never read whole. The same
segment logic reads either: a sampler reads segments of pool buffers with
random access, an editor and a multitrack read segments of files as a stream.

**A session holds metadata**: an edit of the audio editor is a new segment
list over files that never change, as an edit of the multitrack already is, so
cut, copy, paste, undo and redo move no samples at any length. **The RT server
plays and previews**, reading files ahead of the playhead; **the NRT server
processes**, reading spans from disk and writing a new file that the list then
names, temporary until a save keeps it. Renders share no state, so several
NRT instances run at once, and the RT server plays beside them. **Drawing reads the files' peaks**,
composed by the host, so it needs no server.

**The server is the module of audio functions, not of editing logic**: no
command exists for one application's verb. That retires the commands added
for the editor's verbs (`/buffer_gain`, `/buffer_reverse`, `/buffer_mix`,
`/buffer_render`); an edit's processing is a def rendered offline.

The model, its decisions and its milestones are in
`crates/clausters-apps/PLAN.md`, "The turn: an application's takes live on
disk"; the server's half is the server plan's `S21`-`S23`, the document's
`O34`, the host's `G45`.

## A render's progress is a window prop, not a status line (2026-10-23)

An edit that renders runs its offline render in the client, and a gain over
an hour takes long enough that the window has to say it is working. The
status bar is where a window says things, but by design nothing on the wire
writes a line of it: the bar is the host's account of what the hand did and
what came back, and making an owner re-send that would carry a fact back to
the machine that produced it.

**A render's progress is the one fact the host does not have**, so it crosses
as the window's `progress` prop -- a fraction in `0..1`, with
`progress_label` -- which the host draws at the right end of the status bar
as a name and a bar, and a negative value takes away (OSC has no null). It is
state rather than history: a second render replaces it, and the log keeps
only what the host did. The client sets it from the progress the render
reports, at most ten times a second, and takes it away when the render ends
either way.

## A render is carried out beside an editor's work, not in its queue (2026-10-23)

An audio edit that makes samples is an offline render, and a gain over an
hour is a long one. Both clients used to carry a run's awaits out in order:
the Python client on the window's event loop, which a render blocked, and
the page in the editor's queue of work, which a render held. So a second
file's edit waited for the first file's render, though nothing in it
depended on that render: the operations already lock per file, and the
coordinator resumes a run by its number.

**A run that stops on a render hands the render out and lets the editor go
on.** The Python client carries it out on a thread of its own when the run
is on the window's loop, and posts the rest of the run back to the loop, in
a turn, when it lands; a script's call still waits for its end. The page
carries it out beside the queue and queues the rest of the run when it
lands, and a page's promise still resolves at the end. A batch's endpoint
lock covers each request that waits on a `/done`, never a render, since two
waits for one command's `/done` on one server cannot be told apart but two
renders share nothing.

The trade-off is in what waits. An edit of the file a render is out on is
refused while it is out ("the file has pending work", which the window's
actions already read) rather than queued behind it; an edit of any other
file runs at once, and two renders land in either order, each committed to
the file it was made on. A history step is ordered by when entries commit,
so an entry of a render that lands later is later in the history. Waiting
for every member's queued work, which a history step does before it redraws,
does not wait for a render out: that render commits after the step, and
waiting on it from inside the queue its rest is queued on would never end.
A page or a test that wants everything landed waits from outside the queue
(`AudioDomain.settled`).

## An editing application holds its engine, and the server holds no application's lists (2026-10-23)

The first turn (above, "An application's takes live on disk") put the audio
editor's take on disk as a segment list, and put the list in the server: a
`/buffer_stitch` whose parts name files, read by a stream reader inside the
server, with the editor's peaks measured by server renders. Measured with a
pattern of copies and pastes that reaches hours (ten seconds pasted five
times, that minute nine times, those ten minutes six times, and on), it
fails in three ways. A paste flattens the clipboard into the list, so the
list grows with the product of the pastes (6, 51, 351, 2,451, 12,251, 49,001
parts) rather than with the work. Every edit rebuilds the list and sends it
whole, to the server and to the window, so an edit costs the take's size
(784 ms at 163 hours, in the editor alone). And at about 2,500 parts the
stitch outgrows a packet: the server never receives it, the editor waits for
its `/done`, and the application hangs.

The cause is not a slow function but where the model lives. The server is a
real-time sound server, close to a plugin host; an editing application
handles its information otherwise. The field's editors keep the edit
structure, the disk reading and the peaks in the application, sharing
immutable blocks between the take, the clipboard and the history so a paste
costs what it edits, and a thread of the application reads ahead of the
playhead into one ring per channel; the real-time engine receives only
samples already read, and an edit sends it nothing.

**So an editing application holds its engine.** The audio editor and the
multitrack are each one program, natively and in a page: the host, the
application's domain and the engine, embedded and spoken to by direct calls
(built commands through the engine's FIFO, the transport read from
atomics), with no OSC and no external channel between them. The
application owns the take's structure, its reading into rings an engine node
consumes, its peaks and a multitrack's session file (the audio editor's
was withdrawn on 2026-10-25: a save consolidates its take, so it keeps an
edit in progress for nothing), all through the core's functions,
identical bit for bit in both places, and written once for both
applications. A client drives the application by its handler's verbs, and
an effect a client sends is added to the application's own list of effects,
which loads it into its engine.

**The scope is these applications.** The clients keep their live, offline
and embedded servers, the server and host to client design stays, and so
does the shared memory between them. The server's transports keep their
role: patterns and sound generated in real time, sample-synchronous playback
of files, and OSC and MIDI messages. What the server held for an
application's domain is audited and removed (`crates/clausters-server/PLAN.md`, `S23`).

Three answers of the user the same day set its edges. The application
speaks to its engine with built `Cmd`s, never OSC, building them with the
server's own def compilation taken as a library. The audio editor edits
sound files only: a `Buffer` lives in another server, which the
application's engine does not reach. And an editing application in a page
requires cross-origin isolation: the rule that the page's engine never uses
shared memory, so as to embed in pages whose headers nobody controls (above,
"The browser engine is one wasm instance inside the AudioWorklet"), did not
hold up, and does not bind these applications.

The trade-off: the application now carries an engine and a reader thread of
its own, and a page needs shared memory between its worklet and its worker
(a `SharedArrayBuffer`, wasm threads and origin isolation). In exchange an
edit costs the edit, nothing crosses a process boundary per edit or per
block, and the server's surface stops growing with the applications' needs.
The plan is `crates/clausters-apps/PLAN.md`, "The second turn: an editing
application holds its engine".

## A take is a tree of shared parts, held by reference (2026-10-24)

Context: a copy and paste pattern that reaches hours (ten seconds copied and
pasted five times, the minute that makes copied whole and pasted nine
times, and so on) made the audio editor's take a flat list of 49,001 parts
at 163 hours. Each paste wrote the clipboard's parts into a new list as long
as the take, the clipboard and every history entry carried the list as
JSON, and the window was sent it whole: the work of an edit followed the
product of the pastes before it, and the last ones took most of a second.
The second turn left the structure to this milestone: bounded blocks of
samples shared between the take, the clipboard and the history, or regions
over files, or a tree of either.

Decision: **a tree of the parts the list already has** (regions over files),
balanced by height and with immutable nodes shared by every take that holds
them (`clausters_document::parts::Tree`). A span, an insertion and a
removal make the nodes on the paths to their seams and share the rest, with
the flat list's arithmetic and its merge rule at the seams, checked against
it. Whatever holds a take holds a reference: the clipboard document names a
copy the application keeps (`HeldCopy`), a history entry names the take
before and after by a number held beside the files it reads and let go of
with them, and the window is handed the tree in the same process
(`{"shared": n}`), whose picture the host composes from the nodes a column
holds whole, each node's summary kept by its identity. Measured in release
over the pattern carried to 190 hours and 58,800 parts
(`crates/clausters-gui/tests/shared_blocks.rs`): a paste answers in 0.01 ms from the
first to the last, an undo or a redo in microseconds, the window is told
about 830 bytes, a whole picture is drawn in a few milliseconds reading a
few thousand parts, and memory grows under a megabyte.

Rejected: bounded blocks of samples. A copy of a span would render its two
partial blocks into new ones, so a paste writes samples, and an ordered
array of blocks still costs a paste the take's length, which only a tree
avoids. The parts already name immutable files, so the tree shares them
with nothing written. Also rejected: keeping the JSON forms and making
them faster, since a list written out per edit costs the list however fast
it is written.

## A member's run is driven in its application's process, and JSON is spoken only at a client's door (2026-10-25)

*Decided with the user, 2026-10-25, reviewing the audio editor's code
before the multitrack is put on its modules.* The coordinator's runs were
written in JSON (2026-10-21) because two client languages carried them out,
one synchronously and one not. Since the GUI host's application holds the
editor's engine (`X30`), its only caller is Rust in the same process, and the
JSON had become four doors deep for one gesture: the application wrote a
request as text for the context, which wrote one for the coordinator, which
wrote one for the context again and for the editor, each answer parsed back,
and most awaits were answered at once by that same caller.

**The run stays and its driver moves beside it.** A member's action is still
a run of ordered effects that stops on an await and unwinds a failure through
the cleanups it passed; what changed is who answers. The loop that answers the
awaits is the context's (`Editing::start`, `land`, `query`), over what only
the caller does (`editing::Caller`: a file's header, the files on disk, steps
carried out on its turn, files deleted, renders called off), and the one await
handed back is a render, which the application runs on a thread of its own and
lands. Awaits and answers are typed; the playback's JSON door went.

**And the vocabulary went after it (2026-10-29).** The first pass left the
coordinator calling the context and the editor by their doors over values
(`{"verb": "binding"}`, `{"verb": "operation", "action": "pendingRepairs"}`),
which is the same vocabulary without the text. The coordinator now calls them
by methods: an action enters typed (`AudioAction`, read once from the door's
JSON by `Editing::start`), an outcome is the editor's `Outcome` with typed
fields (the file a window named, the files to open, a new file's shape, the
disk to look at, a cut's second half), an operation's answer is the
protocol's (`application::runtime::Protocol`) and the member's end of it
(`Operated`), and what the application carries out of a run (files deleted,
renders called off, a clipboard lease let go, by its number now) is typed
apart from the window's effects. The JSON doors read a request into those
calls and write the answer out, so a client's answer is the same.

**What stays JSON, and why.** The window's effects, since the host draws them
as it draws any client's GuiDef and props; a run's result and a client's
answers, since a client's door (`/gui_app_call`) reads them; the facts an
editor is built from; and every door a client or the C ABI binds. A typed form
of those is a change of the protocol, not of this design.

**What it keeps out of the multitrack's way.** The engine reads a take per
reader, not per audio file (`HeldTake::reader`), the application that holds
the engine drives any member (`app_engine::app::App`), and what is handed on
by reference is kept per editing context (`audio::shared::Shared`) rather than
by the process, so a member that leaves the context lets go of what only it
named.

## A WAV past 4 GB is closed as an RF64 under its own name (2026-10-28)

**Context.** A save writes the take into the file it was opened from, and
a `.wav` the hand pasted to hours outgrew what a RIFF's 32-bit sizes
count. The writer refused at the write that crossed 4 GB, after writing
four of them, and the length is only known at the close for every writer
that streams: a render, a recording, a page's writer in pieces.

**Decision.** Every WAV written keeps an RF64's room: a `JUNK` chunk the
size of a `ds64` before its format, which makes its header exactly as long
as an RF64's. At the close, a body past 32 bits rewrites that header in
place as an RF64 (`RIFF` to `RF64`, `JUNK` to `ds64` with the real sizes)
and keeps the name it was given. This is how EBU Tech 3306 says to write a
WAV that may grow, and what the field's recorders do.

**Consequences.** One rule in `pcm::header`, so the native writer and a
page's writer, which both ask for the header at length zero and again at
the close, agree without either knowing the length beforehand. A WAV
written here is 36 bytes longer than the canonical 44-byte one; every
reader skips a `JUNK` chunk, and the server's readers already took an
RF64 named `.wav`.

## A multitrack's tracks are read by its application, from their files (2026-10-29)

*Decided with the user, putting the multitrack on the audio editor's
modules.* A client's multitrack read every take whole into a server's
buffer and played each region through a clip of readers over it, which an
hour-long take, or a session of four, makes a load of gigabytes before the
first sound.

**A track is one take the application reads.** The multitrack application
(the GUI host's, as the audio editor is) reads each track's regions from
their files into a fed stream per channel of the track, as it reads an audio
file's parts, and the engine plays that stream with one reader per channel
(`mt.feed`). What a region does to what it reads -- its place, its window,
its playrate, a loop around its source, its edges and its gain curve -- is
the core's arithmetic, once (`clausters_core::takes::regions`), heard against the
old clip reader to 1e-4. So an edit of a track's regions hands the engine a
new take and makes no node, a session opens in the time its headers take,
and the process does not grow with its takes.

**What this changed, on purpose.** A region plays by the implicit channel
map, a mono source at unity on every channel of its track, and a track is as
wide as its widest region; a mono take on a track that was declared stereo
is a mono track now, panned into the master as a track is. A region's edges
keep the multitrack's own rule (each capped at the span), not the audio
editor's (half the part), so a region sounds as it did. A region's gain
curve is read per sample, where a clip's was a control bus a block.

**Where the peaks are.** A session's takes keep their peaks in the session's
own `peaks/` folder, measured once by a render when they are missing, never
beside the user's files, which a session neither writes nor copies.

**The notes and the roll go with it.** An event lane's feeder is a struct
the server and the application's engine both hold, so a box of notes plays
on the application's engine, and its roll opens in the same application, one
editing context, so an edit in either is one history.

**`--session` opens that application.** The host's own multitrack path, its
in-process server and its player are no longer started for a session.

**The roll plays on a transport of its own.** A roll opened from a box plays
its sequence on an event lane of a transport the window takes from the
engine, as a client's notes editor does, so its pass never moves the
multitrack's.

## A script's multitrack is the window's while it is open (2026-10-29)

*Decided in the plan the user approved for moving the multitrack onto the
application.* With the multitrack in the GUI host's application, the
`Multitrack` a script built or read from a session is no longer what any
editor edits: the window holds one of its own. Two copies that each take
edits are two multitracks that drift.

**While the window is open the script's multitrack is the window's.** Its
objects ask the application through the door (`handle`): a read answers what
the window holds now, and a change made through an object is an edit of the
window's, recorded in its history under the label the object gives it, so the
window's Ctrl+Z takes back what the script did. `multitrack.history` is then
the window's history; a block (`with multitrack.history("tidy")`) applies each
change as it is made and records them at its end as one entry. **When the
window goes it hands the multitrack back**: the close carries the multitrack
as the window left it (`/gui_closed id json`), and the script's multitrack
holds that from then on, its own again.

**A page cannot read through a promise.** A call to the host is asynchronous
in the web client and the multitrack's objects answer at once, so a page's
multitrack keeps a copy: a change is made in it and forwarded to the window in
order, and the copy is brought to the window's after each of the page's own
changes and steps and when the window closes. The surface is the same in both
clients; this one difference is named in the web client's prose.

**What a hand does is told, not read through a promise** (decided by the
user 2026-10-30). Of the two ways to bring a hand's change to a page's
reads -- the application telling the page each change, or every read a
promise -- the first keeps the multitrack's surface as it is in both clients
and asks almost nothing of either: the host tells the window's opener
`/gui_app_changed window version` after a gesture, a verb or a step in the
window (or in a roll opened from it) moves the context, and the page brings
its copy to the window's as it does after its own changes. The script reads
the window at every read and needs nothing of it. The opener's own calls are
not told, since it already follows them.

## The server keeps no command an application's editing made (2026-10-29)

*Decided by the user 2026-10-29, auditing what is left of `S23`.* "The
server is the module of audio functions, not of editing logic" (2026-10-22)
is read to the letter: every command the server grew for an editing
application goes, whoever else came to use it. So `/buffer_stitch` goes
whole, joins over buffers as well as lists over files, with `/buffer_parts`;
`/buffer_peaks` goes with the summary the server kept on every buffer, and
a host draws a server buffer from samples it reads, summarized with the
core's measure; `PeaksOut` and `/transport_cue` go. What a live client plays
and records with stays: a buffer's reads and writes, `/buffer_touch` (a
peer's write announced) and `/buffer_stream` (a recording's progress), and
the transport's play, stop, locate, loop, end mark, fade and follow. The
applications measure, read and join their takes themselves, with the core's
functions (`crates/clausters-server/PLAN.md`, `S23`).

## A live parameter's undo writes the value it had (2026-11-02)

*Decided with the user, opening `X26` (`crates/clausters-apps/PLAN.md`).* A
panel's control bound to a node's control is not the only writer of that
parameter: a controller through the server's MIDI bindings, another client,
a plugin's own window, a bus and the script's `/gui_set` all reach it, and the
host sees them only as a read-back that differs from what it showed. So an
undo of the hand's last move may find the parameter somewhere the entry never
left it.

Three answers were weighed. **Dropping the parameter's entries** when another
writer moves it is the rule the host's text field already has (`/gui_set
value` starts its history over), and it was the first proposal; it reads a
parameter as a document the script replaces whole, which it is not, and a
parameter a bus drives would never have an undo. **Refusing the undo** while
the value differs keeps an entry nobody can walk past. **Writing the stored
value** is what audio software does with a parameter's undo, and what was
chosen: an undo writes the entry's first value and a redo its second, whatever
the parameter holds; a writer that keeps driving it takes it back on its next
write, which costs nothing, and a controller left where it was may disagree
with the value until it moves, as it does elsewhere.

The rule has a general half and a half that applies only here. **For every
application**, what is played is not an edit: live input makes no entry, a
hand's gesture is one, and a recording pass is one entry of the application
that records it (`docs/app-behavior.md`). **Writing the stored value matters
only where a value has several writers**, which is a live parameter. A
document has one owner and nothing changes it outside its history, so its
undo restores exactly what was there, which is the same thing seen from the
side where nobody else writes. A multitrack's knob over an automated port is
that case already: the hand holds the port while it holds the knob, and
nothing is written or recorded.

## An id from outside is taken in, never trusted (2026-11-10)

A sequence's events and curves, and a multitrack's tracks, take lanes,
regions, markers and curves, each share one id space, and the views name what
they draw by those ids. Two things under one id are drawn as one and edited
into each other: a roll that met a pedal curve under the id of a note's bend
wrote each one's points into both on every edit, until the host asked for a
384 MiB vertex buffer. The ids were minted by a counter, but some code
computed them by hand and every door that brings ids in (a file, a client's
list, a whole sequence restored, a pasted block) trusted them.

The rule is now **generation by construction and reconciliation at the
door**, not a check of every id on every edit. What the document makes it
mints. What comes in is taken in once, where it comes in:

- **A sequence** repairs whatever it is given whole (`events::ids`): a file
  read, a MIDI file, a client's JSON, a `Restore`, a derived page, a
  `SetEvents` list. **The events choose first**, because an event is named by
  other events (a join, a slur's ends, a selection) and a curve only by the
  views that draw it; a curve that loses its id is renumbered and nothing
  else notices. One event or one curve coming in is checked alone. A curve
  naming an id the sequence holds as another kind of thing is refused, since
  the caller meant something this sequence has as something else. What a
  repair renumbered is in the edit's answer and in the log.
- **A multitrack** is repaired when it is read (`multitrack::ids`), but an
  intent that names ids (a track list, a take lane stated whole, a split's
  halves, a join, a new marker) is **refused** when one already names
  something else. Its ids are the caller's, minted through the handle, and an
  intent is absolute: renaming what it brought would apply something other
  than what was sent, and the client would hold objects under ids that no
  longer name them. The multitrack keeps no counter, so its next id is one
  past everything it names, markers included (they were left out of one of
  the two minting functions).
- **A symbolic score** repairs repeated item ids before every operation and
  at the end of reading a document. The reader itself numbers the parts of a
  note split across a barline under the note's one id until it joins them, so
  inside the reader a repeated id is the item's and not a clash.
- **The general tree** keeps refusing a document whose ids name two different
  nodes, as before; a members list that would make one is now refused too,
  since it would leave a document no reader opens.
- **The host mints no document id.** A note it copies (the tail of a cut)
  goes with none, for its owner to name.
- **A transformation keeps identity where the thing is the same thing.**
  Writing a sequence as notation renders a page numbered from one; its notes
  that are the performance's notes take back their ids, its curves the ids of
  the curves they are, and only what the page adds is minted, with every
  reference renamed at once. A cut made in a window is read as the region it
  was cut from, not as a new box.

## A file says which application it belongs to, and the format is the file's (2026-11-10)

**Context.** The host's flags named its applications by history: `--session`
opened the multitrack because it was once the only application with a
session. And the roll converted a sequence between MIDI and notation in
place, as though one sequence were every format at once, so what one format
holds and the other does not (a performance's joins first) was lost by a
switch of mode.

**Decision** (the user's).

- **The flags name the applications**: `--multitrack`, `--score`, `--audio`
  and `--roll`. `--session` is gone, with no alias: the project is before
  1.0 and no client launches the host with it.
- **A session file stays `.json`, and says whose it is.** *(Superseded:
  see "An application's file has an extension of its own (2026-12-06)" below; the metadata stays and the default went.)* Every
  application's file is JSON, so the extension cannot tell them apart; the
  file's `metadata` names the application (`{"application": "multitrack"}`).
  The three writers (the crate, both clients) write it, every reader defaults
  a file without it to the multitrack and refuses one that names another. It
  is an added field, so the session format does not move.
- **The format is the file's.** A sequence is opened *as* a file of one
  format -- MIDI 1.0, MIDI 2.0, MPE, MEI or MusicXML -- the roll offers only
  the editing mode that format supports, and a change of format is an
  explicit conversion of the file into another. The alternative, a table of
  what each format holds and what a switch carries or keeps aside, was not
  taken: it keeps one object pretending to be several, which is the
  confusion the decision removes. The design is in
  `crates/clausters-apps/PLAN.md`, Future directions, "What a sequence is,
  as a thing that is edited, and what a change of representation keeps".

  *Built 2026-11-11 (`X44`).* The roll's file reuses the score editor's: the
  file runtime (prepare a revision, store it, confirm it, change the window's
  document by the closing rule) became `clausters_apps::file`, one module for
  every window whose document is one file, each editor saying only how its
  document is written and read (`FileWindow`). A store step now carries bytes,
  since a MIDI file is not text; its JSON form keeps a text document as text
  and writes any other in hex, as a render's score is. The applications crate
  links the MIDI file reader and writer (pure Rust) so the roll's file and the
  score's export are written by one function, and the engraver stays a port
  the host hands in (`Editing::read_scores_with`), as its outlines are.

## The applications' engine is a server, and the applications its client (2026-11-22)

**Context.** The engine an application holds was the server's engine and
translator taken as a library, with a part of the server's serving loop
written again beside it (the garbage, the node ends, the event lanes, the
transports' state). A script was to reach that engine as a server (the
user's decision: the GUI host's engine is a script's default server), and
the engine's command FIFO has one producer, so the script's door could not
be a second translator: two mirrors of one node tree, two buffer tables and
two id allocators over one engine would disagree.

**Decision.** The engine is served by the server's own loop, in the
application's process (`OscServer::embedded`: no socket, NRT jobs on a
thread natively and inline in a page, time on the engine's sample clock).
The application is its client in the process, with typed doors instead of
OSC: it builds commands with the server's translator, sends them through
the server's handle, tells the server what they moved of a transport so a
client watching it sees it, and takes back only what is the application's
(a transport's cue over, a transport stopped on its end mark, an entry of
its own lanes). The applications allocate from one half of every id space
and a client of the engine from the other, by the arithmetic every client
split already uses (`IdShare`), and the engine an application opens has
more transports than a server's default so that half of them still leave
room for many windows.

**Consequences.** What the application repeated of the loop is gone, and a
fix to the loop is a fix for both. A script playing on the applications'
engine shares its transport 0 with the multitrack, which plays on it, as two
clients of one server share it. *(Superseded 2026-12-01: a multitrack takes
a transport of its own, "A multitrack's window takes a transport of its
own".)*

## A window asks before a close unless its client says it keeps the work (2026-11-23)

**Context.** A window asked before a close lost unsaved work only where no
client held it, and "a client held it" was read from who opened it: any
`/gui_app_open` made the window the client's. The code editor opens its
menu's applications through that door, as a client of the host in its
process, so none of them ever asked: closing a page with unsaved changes
lost them (found by the user). A script's sound file is the same: the
audio editor writes it only when it is saved, and the script keeps no copy
of the edits, yet the window asked nothing either.

**Decision.** Who opened the window is not the question; whether anyone
keeps the work is. The opener says so: `keeps` in the options of
`/gui_app_open`, which a client's handler sends when it takes its structure
back as the window goes (the multitrack, the score and the roll editors of
both clients), and the audio editor does not. Without it the window is the
work's only holder, as a standalone host's is, and a close of unsaved work
asks, whichever close it is. Asking is the default because a question too
many costs a click and a question too few costs the work.

**Consequences.** A raw `open_app` from a script asks unless it says
`keeps`, and an application the code editor opens asks as the standalone
host's does. A client that opened a window still hears its changes and its
close (`client_owned` stays the host's record of who to tell); what moved
is only what a close asks.

## A file dialog manages the storage it shows, and the chooser carries the change out (2026-11-23)

**Context.** The code editor's file dialog had a new folder, a rename, a
delete, and in a page an upload and a download, each carried out by the
editor's own platform (`std::fs` natively, the page's script over OPFS).
The applications' Open and Save As had none of them, though the menus that
open them had been made one: in a page a document made with New could not
be taken to the disk, nor a file brought from it (found by the user), and
the page's storage could only grow. Writing the tools a second time for the
applications would have been two implementations of one rule, and the
platforms' third.

**Decision.** The storage's tools are every file dialog's, decided once in
`clausters_apps::forms::storage` (which path a tool acts on, that a delete
asks first) and drawn under the chooser of every form that has one, the
code editor's included. **The change is the host's chooser's to carry
out**: its owner sets `change`, the front does it over the storage the
chooser lists -- the disk natively, OPFS in a page, the browser's picker
and download for the copies -- and the chooser reports `"changed"` and
lists its folder again, as it lists one. In a page the chooser also says
how much of the storage is used. The chooser reports the files selected
(`"select"`) whether or not its value is bound to the dialog's name field,
since the owner of a dialog has to know what a rename or a download acts
on.

**Consequences.** The editor's platform has no storage change of its own
any more, and every Open form has the name field a save had, so a path
typed there opens as one chosen. A change is written into the chooser and
kept nowhere, so a window built again never repeats a delete. The copies
are a page's alone: natively the storage is the disk, and they are not
shown.

*(2026-11-26.)* The tools moved into the host's `file_dialog` element,
which every application's file form now is, and `forms::storage` went
with the forms' chooser: the rule is still decided once, in the host
(`file_dialog::storage`).

*(2026-12-03: the delete is a page's alone, as the copies are.)* On the disk
it removed for good, past the desktop's trash, and with no file selected it
took the folder shown and everything in it, its second press on the same
button being the whole confirmation: a folder of notes outside version
control was lost to it. A dialog for opening and saving is not where the
disk is managed, so nothing replaces it there, and the host refuses the
chooser's `remove` too, which no client reaches the disk by. A page keeps
it, since its storage has no other manager and would only grow, and there a
folder goes only once it is empty.

*(2026-12-03: the tools are the chooser's, and the dialog enables them.)* The
dialog had both of them take the name of the file being saved: a new folder
was named by the field that held `untitled.py`, and a rename needed the new
name typed there over a selection. The chooser now does each tool on what is
selected and shown, its name typed in the list as a file explorer has it, and
does only what its owner lists in `tools`, so what a dialog admits is one
list (`file_dialog::storage::enabled`) and no second implementation. A save
enables New folder alone: it is where a document is written, and an entry
renamed or deleted by a hand aiming at the name is work moved from under
whoever else has it. A delete acts on the entry selected and never on the
folder shown.

*(2026-12-03: what may lose work is asked in a dialog over the file dialog.)*
A delete and a save over a file were confirmed by a second press of the same
button, the question in a quiet line under the files, where it was not seen.
They are one alert dialog now, in the file dialog's own tree, with the name,
the folder and Cancel under the keys. The host had one dialog at a time in
reach, so a dialog in another's tree is what stands over it (`modal_start`,
`dialog_of`); it is drawn whole in the batch over the first one's, which is
why it holds words and controls and no texture view.

*(2026-12-03: a save has the copies no more, and a page's storage has an
entry of its own.)* A page's save showed Upload and Download, which nobody
saving needs, so the same dialog looked different in a page. They were there
because the file dialogs were the storage's only manager; the File menu of
every application has **OPFS** now, in a page, which opens the same dialog
with nothing to choose (`manage`). It is a verb of the window the host
performs, as the key sheet is, and not a form of each application: what it
shows is the page's and no document's, so no application has an answer to
give, and four of them and the code editor would have had the same one. The
host puts it in over the window and frees it as it closes, and a window its
owner defines again meanwhile keeps it.

*(2026-12-04: the button chooses the folder selected, and only the choice
falls back to the folder shown.)* A folder's dialog answered the folder shown
whatever was selected in it, so New Project made a project of the folder
above the one the hand was on. The platforms' dialogs choose the one selected
and fall back to the one shown, and so does this one, with the field naming
which it is. The fallback is what lost a folder to the old Delete, so it is
the choice's alone: the tools act on the entry selected or on nothing. The
button could only be trusted to the selection once the dialog's was the
chooser's: the secondary button moved the one without telling the other, and
a hidden or removed entry stayed selected for the dialog. A delete picked in
the chooser's menu, or in the code editor's tree of a page's project, went
unasked; the chooser now does none by itself and reports it, so an owner that
asks nothing deletes nothing. An upload over a file that exists is refused,
as a rename is: the browser's picker is the front's, so there is no moment
before the copy at which the dialog could ask.

*(2026-12-04: what is deleted on the disk goes to the desktop's trash.)* The
chooser refused a `remove` on the disk, and the code editor removed an
environment's folder for good, whatever else was in it. Both are one function
now, `host::trash`. The file dialogs still delete nothing on the disk.

**There is no delete for good to fall back to**, and no platform is trusted to
agree. On Linux the `trash` crate copies to the user's trash, and then removes,
what is on a disk with no trash of its own; it is called only where it
renames. On Windows the shell deletes for good what it cannot recycle (a
network drive, a bin turned off, an item larger than its bin), its flags ask
for the bin "if possible", and the crate leaves it to them; so the operation is
made here, with a listener that is asked about each item and stops it when the
shell says the item will not be recycled. The shell is not always right about
that: run on Windows (2026-12-28), it said a file larger than its bin would be
recycled and deleted it for good, telling the listener only afterwards. So what
goes there is first given a second name beside it, a hard link of each file,
which takes no room, and is put back from it when the bin has not kept it
(`host::trash::guard`). An entry that cannot be given one stays: a disk with
no hard links, and perhaps a folder kept in step with a server. The size of
the bin is in the registry, but that is a guess at the shell's answer, and an
open file cannot be copied back to a disk it has filled. On macOS the system's
call answers an error for a disk with no trash, and is used instead of the crate's default, which drives the Finder by a script.
A link is refused on Windows, where what the shell does with one has changed
between versions. `trash_by_hand` is what a port runs first, and
`platforms.yml` runs it on Windows and macOS. A program's
own files, a render or a cache, are no reader's and are removed as before.

*(2026-12-18: a page's storage is managed as a file explorer manages a
disk.)* File > OPFS removed a folder only once it was empty, and selected
one entry at a time: a folder of takes was emptied file by file, and nothing
was done to several at once. The storage is not a document's and has no
other manager, so it follows what the file explorers of every desktop
platform do alike: Ctrl or Command adds an entry, Shift a range, Ctrl+A all
of them, a sweep from where there is no entry the ones it crosses (the
host's marquee, which a chooser asks for as a patcher does), a click there
none, a drag carries the selection it starts on, every tool acts on the
whole selection, and a delete is asked once for all of it, naming the
entries, and takes a folder with what it holds -- as a delete for good does
on each of them, after a question. Only a rename stays of one entry: the
explorers differ on several (one renames them all by a pattern of numbers,
the others open a dialog of their own), and none renames one of a selection
of several. The chooser selects several where its owner says `multiple`,
which the storage's own dialog does, and so does the code editor's project
tree, the same explorer over a project's folder on the disk as in a page;
`change` takes a list, so one question gives one batch, and what a batch
made is selected together. A delete on the disk is unchanged: it goes to the
trash, a folder with what it holds, as it always did.

## A dialog is a child of its window held closed, never a page of a stack (2026-11-27)

The dialogs an application may ask in had to be in the window from the
start, since an editor answers with props and never with nodes. The
protocol had no place for them but containers, so they sat on the pages of
a `stack` in the window's flow, with an empty first page, and opening one
was the stack's `index`; the host's `file_dialog` stood in the same way.
The stack's `"h": 0` did not make it take no room: a container's floor is
its largest page's, and an empty page keeps its margins, so every
application had an empty band over its status bar and a gap above it, and
the code editor's bar, whose file dialogs stood at its end, lost that width
too.

A dialog is the window's, as its menu and its status bar are, and nothing
of it belongs in the window's flow. So a modal `layout` takes **`open`**: a
dialog defined with `"open": false` is in the tree, numbered and corrected
like any widget, and is placed nowhere until its `open` is set, when it
comes up over the window as one defined there does. A dialog, up or not,
takes no room and no gap. The applications' dialogs (`forms::dialogs`), the
close form (`closing::held`), the code editor's own and the host's file
dialog (whose card is the element itself) are children of their window,
closed; opening one corrects its `open`, and one opened while another is up
takes that one down first. The stack is a container for pages again and
holds no dialog; the clients' `dialog` builders take `open` as well.

## What was used recently is the host's, and a menu lists it by the kinds of file (2026-11-28)

Two lists said what a hand had used: the code editor's recent files, kept
in its preferences, and the file dialog's recent folders, which lasted one
run of the host. They were one rule written twice, and no other application
had an Open Recent. The list could be the host's or the applications'
crate's. It is the **host's** (`host::recent`): every application chooses
its files through the host's file dialog, so the host sees each choice, and
the host draws every menu, so it can list the files where a menu asks for
them. An application's crate runs in a client's process as often as in the
host's, and would have to be told each choice back. A window's owner says
what it opened another way (a command line's file, a save over the file it
has) with the window's `used` key, which, like `focus` and `looping`, is no
prop.

**A menu asks for the files by their kinds, not by its application.** The
Open Recent entry names the extensions its Open opens (`recent`), and the
host lists the files used of those kinds. That way the notes editor offers
the score the score editor saved, and no application offers a file it does
not open. Every file's kind names no extension, so it is left out of
that list: an open always offers it, and an Open Recent that took it would
list every file used. The code editor's therefore lists its language's
files, where its own list held every file it had opened; another file it
opened is a press away in its folder, which the dialog's places list.

**Kept across runs, and checked against the storage.** Natively the list
is `recent.json` in the data directory, read again before every change and
every menu that shows it, so the code editor and a standalone multitrack
sharing it each see what the other used. In a page it is the same file in
the page's storage. A host started `--headless` keeps nothing, as it keeps
no window sizes: its hand is a script's. A path the dialog's tools remove
or rename leaves or moves at once. Natively a menu showing the list first
lets go of what the disk no longer holds. A page checks its list against
its storage once, as it reads it, since only the page changes that
storage. The editor's own rule was different: a file left its list when a
read of it failed. It is gone, and a file that cannot be read is said so
by the application that tried to read it.

## A multitrack's window takes a transport of its own (2026-12-01)

**Context.** Every application of a host plays on one engine, and a
transport is a resource the server allocates at boot in a fixed number
(64 on the applications' engine, the limit of the shared segment's table,
half of them the applications'). The audio editor, the roll and the score
page each took one as their window opened; the multitrack played on
transport 0, the one addressed by number. So two multitracks open on one
engine bound the same transport, a play in one moved the other, and a
script's stop of transport 0 stopped the multitrack.

**Decision** (the user's). A multitrack's window takes a transport from the
applications' share as it opens and gives it back when it closes, as every
other window does; opening another file in the window keeps it, so its play
cursor reads the same one. Transport 0 is left to whatever addresses it by
number. Two other shapes were weighed and set aside: one instance per
application, whose documents share its transport, and a transport lent to
whatever plays, taken on play and given back on stop. The second needs the
server to freeze a group with no transport, since a stop *is* the binding,
and a window that has not played to draw its play cursor from no clock.
**The server's resources stay what they are**: the server knows transports,
not windows, and about 31 application windows open at once is not a case to
design for.

**Consequences.** `MULTITRACK_TRANSPORT` and the op that bound a group to it
are gone: the multitrack's playback holds its transport as the other
playbacks do (`clausters_editing::pass::Held`) and names it in every op.
Every application now has the one rule, and a script on the applications'
engine shares no transport with any of them.

## A client's free is handed to the application, which makes again what it lost (2026-12-01)

**Context.** A panic silences every server the client uses, the
applications' engine included, and that stays (the user's decision): the
alternative, splitting a panic by id share, would make every use of a
server a case of its own. But the applications did not come back. After a
script's `panic` on the engine, every synth an application had made was
gone and nothing made it again: each playback still held the handles of
its nodes, so a play rolled an empty tree, and the windows said they
played. A client's stop did not even reach the applications' transports,
since the server did not know which groups they bound, and a session on
the engine stopped only 16 of its 64 transports.

**Decision.** The application learns what a client did to it from the
server it shares with the clients, by cause and not by inspection. The
server records the groups an application binds to its transports (as it
records a client's `/transport_group`), so a client's stop reaches the
engine; it hands the application a client's roll or stop of a transport
(`Handed::Run`) and, for a client's `/node_free`, `/group_freeAll` or
`/group_deepFree`, the groups at the top of the tree the free reached
(`Handed::Freed`; every one for the root). A playback's medium is lost when
a node it made is gone or stands at the top of a group a client's free
reached (`Medium::lost`), and the editing context, on its turn, clears each
lost playback, keeping its transport, and makes it again over its document
(`Editing::recover`). A session on the engine is reconciled with it as
`attach` reconciles a server it did not boot.

The cause was chosen over inspecting the tree because a playback's handles
are groups and graph instances, which a `/group_deepFree` leaves standing
empty, and a node's end is ambiguous: the application's own edits end
synths inside groups it keeps. A client's free is unambiguous and the
server already decodes it.

**Consequences.** One rule for every application, in the shared playbacks
(`clear` and `close` split in all three, `recover` on each) and one call on
the application's turn. A playback that lost a node is made again whole,
even where only some of it went; that is what a file change already does.
A medium over a client's own server (the `Applier`) answers `lost` with
`false`: a client's own sequence playback survives its panic, since a
`/group_deepFree` leaves its groups and its lane, and its notes are made
again by the next pass.

## An application's window outlives its client, which holds it until it lets go (2026-12-01)

**Context.** A client reached only the windows it opened, and lost even
those when the window's document was replaced: its handle was done with the
window. Nothing said what became of an application's window when its client
went, and the code editor freed every window of a session that ended, the
applications' with them, so what a hand had made there since was gone. The
user asked that a client be able to reach what was made by hand, which needs
it still to be there.

**Decision.** An application's window is a document of the host's, and lives
as long as the window does, never as long as a client. A client holds the
window it opened, or one it took by its id (`/gui_app_list`,
`/gui_app_open` with `{"window": id}`), until it closes it or lets go of it
(`/gui_app_release`, a handler's `release()`): its structure is then handed
back as a close hands it, and the window goes on as the host's own, asking
before a close loses its work, until a client takes it. A window whose
document is replaced stays its client's, which reads the new one with
`read()`. A window the program the host runs in opens (the code editor's own
menu) is the host's own from the start, so a script takes it. When a session
of the code editor ends, the applications' windows it held are let go of and
its other windows freed, so a restarted session finds the work and takes it
again. A host a script booted is that script's process, and ends with it.

**Consequences.** One client holds a window at a time; another's take is
refused until it is let go of. A client that goes lets go of what it holds:
the host hears a TCP or WebSocket client's connection close and lets go of
its windows, and a client on UDP, which is never heard going, lets go of
them itself when its host handle stops and, in Python, as its interpreter
exits. A process killed outright on UDP lets go of nothing, so a client
there holds its windows for a time: thirty seconds after it last renewed,
and its handle renews every ten while it holds any (`/gui_app_renew`).
The host keeps the time of each such client and looks at it on its loop's
turns, waking when the next one runs out, and does nothing while no
client on UDP holds a window. A time was chosen over the host asking each
client in turn, since then the host would keep a timer and send for every
client, where a client renews by itself and only while it holds a window.
The price is that a process stopped whole (by a signal that stops it, not
by a debugger, whose renewing thread goes on) loses its windows after
thirty seconds, and a handle that lost one by its time is no longer told
its changes: it takes it again by its id.

## A curve's editor is a view, not an application (2026-12-02)

**Context.** The points editor was opened as the other editors are:
`open_app(curve)` dressed its window with a menu bar (File with Close, Edit
with Undo and Redo, Help), gave it a page of its own in a dock and a size
the host remembered under `Points`, and `edit(curve)` drew the same window
without them. A curve is a script's object, with no file to open, save or
close and nothing to play or cut, so the menu held only what the keys
already do, and the page set a curve beside the take, the multitrack and the
page as one more program. The user asked for it to stop being an application
and stay a heavy widget.

**Decision.** A curve has no application. `open_app` refuses a curve in both
clients and names `edit`, which opens the curve's view: the `curve` element
and the row under it with the segment's shape and the script's own widgets,
a window or a panel beside the code. The editor in `clausters-apps`
(`points::editor`) stays, since it is what a gesture on the curve means, the
entry it leaves in the editing context's one undo order and the corrections
it answers with, written once for both clients; what went is its chrome
(`chrome::App::Points`, the `chrome` option of its door). Its window names
its view (`main`), so its keys and a script's verbs reach the curve, and it
still reads every verb of the window's table, refusing with why what a curve
does not do: play (unless its holder plays it), the clipboard, a grid, a
file and a time ruler.

**Consequences.** The applications are the audio editor, the multitrack, the
roll and the score editor. The audio editor's envelope and the multitrack's
automation lanes, which reuse the points vocabulary and its rules, are not
touched. The curve examples open with `edit`, and the section of theirs that
called the verb a second time for a second window is gone: a second call
over one curve hands back the view already open, as for every other
structure.

## A file moved by a save keeps its id, and its path gets another (2026-12-04)

**Context.** An audio editor's parts name their files by an id, the hash of
the file's path, so a copy and the take it is pasted into agree on it with no
table between them. A save over a file a take reads keeps the old file in the
working folder under the same id, so the undo order still reads it, and the
path then holds other samples. A take of another window that held parts of
that file still named the path: it played and drew the new samples at the old
frames, and a save of it wrote them. Closing the window the copy came from
deleted the renders the other read.

**Decision.** The context keeps which file each path is
(`audio::shared::Shared`). A save that takes a file's place says so: the kept
file has the id, at its new path, and the path names another file from then on,
with an id of its own. Every open take that reads the id follows it, redraws
and hands its list to its player again, and the copies kept for a paste do too.
A closed file's renders are deleted only when no take and no clipboard reads
them; one that another take reads becomes that take's to delete, and the closed
window's working folder stays until nothing under it is read.

The alternative was for a paste to copy the samples into the folder of the
window pasted into. It needs no table, and it makes a paste of an hour write an
hour, where a paste is a reference and costs nothing.

**Consequences.** An id is no longer computable from a path alone once a save
has happened: `Shared::id_of` answers it, and nothing else does.

## A save over a file keeps the old one before anything takes its place (2026-12-04)

**Context.** The save above was two moves: the file into the working folder,
then the render to the path. Where the two are on one disk that is an instant,
but a working folder is in the user's cache and sound files are often on
another disk, so the second move was a copy of minutes with no file at the path
meanwhile, the only copy of the original being in a folder that the next editor
to open sweeps. An error put it back; a process that died did not.

**Decision.** One step, `Step::Replace`: the file is kept first, as a second
name of it (a hard link) where the working folder is on its disk and as a copy
where it is not, and then the render takes its name, whole. A file in a folder
that takes no new file can only be written in place, and every name of a file
written in place changes with it, so that one is always kept as a copy.

**Consequences.** A save of a file on another disk copies it once more than
before, which is what having it in two places costs. Nothing has to be put back
when a step fails, so what did that is gone.

## A save over a file that would lose something asks, and a MIDI file is merged (2026-12-05)

**Context.** Between an open and a save a file is anybody's: another program
writes it, a version control puts another in its place. And a file may hold
from the start what the window has no place for: the notes editor read a
Standard MIDI File into one sequence, so tracks, their names, markers, lyrics,
signatures and system exclusive messages were gone after a save over it. Only
the audio editor looked at its file again, and only to say it had changed.

**Decision.** One module, `clausters_apps::on_disk`, keeps each window's file
as it was last read or written: a document whole, a take by its time and size.
Every editor says a change when its window comes back, and a Save over a file
that would lose something (changed by another program, or holding more than
the window writes) asks `closing::OVER`: Save as, Cancel or Save over it. A
path somebody named is an answer already, so a Save as and a script's save
with a path write, and a script's save with none is refused with the reason
rather than asked in a window nobody may be looking at. A MIDI file is not
rewritten but merged (`clausters_midi::merge`): what changed between the file's
own reading and the sequence is changed in its bytes and the rest is kept, the
result read back and used only when it reads as the sequence. Where it cannot
(an edit the file's tracks have no place for), what would be lost is said in
the question. A multitrack's sequence edited in place asks nothing: one that
cannot be merged, or whose file changed, is written to `sequences/` instead.

**Consequences.** A save reads the file it writes over once more, which for a
document is small and for a take is a stat. The code editor reads through its
`Platform` (a page's storage is asynchronous), so it keeps its file's text and
not an `OnDisk`, with the same words and the same question. A merge keeps a
file's chunks of other makers, and its tick resolution where the edit fits
it; where it does not, every tick is made finer by a whole factor first.

## A window is found as it was left, and what it keeps is declared (2026-12-06)

**Context.** Nothing said what of a window outlives a run, or where. The
code editor kept its open files, its dock and its window in its settings,
one set for every project, and the applications kept nothing: a project
opened again came back with no window, and a multitrack with its zoom and
scroll at the defaults. The user asked for the behavior code editors have
for a folder they open, extended to the audio applications: a project is
found as it was left the last time, with no command to save it. And the
applications keep growing elements whose state has to be kept, so a list
of what is kept would be out of date with every element added.

**Decision.** Three layers, each with one store, and no store names a
field:

- **The application's** (a panel folded, its width and scroll, a divider)
  is the same for every document, and is kept by the host under the
  window's key (`windows.json`, beside the user's configuration; a page
  keeps it in its storage).
- **The document's** (the view of what the window works on: its zoom, its
  scroll) goes with the document. It is told to the window's owner, which
  writes it in its file where the format has room for it (a multitrack's
  view); where it has none (a sound file, a symbolic score, a sequence),
  the project keeps it by the file's path. It is written when the document
  is saved, as the field saves a project's last view with it, and a view
  is no edit, so it marks nothing unsaved.
- **The project's** (the applications' windows open over it, the
  documents' views kept by path, and what each program keeps of it: the
  code editor's files, the one on screen and its arrangement) is the
  user's, kept by the project's folder in the user's data
  (`projects.json`), **never in the folder**: a window moved changes
  nothing a version control sees, and `clausters-project.json` stays a
  marker that holds nothing.

Each element declares which of its props are its kept state
(`Element::kept`), and each window which of its widgets keep theirs and
with which layer (`remember`); the stores hold opaque JSON by stable
names and read it tolerantly. An element added later is kept by declaring
it, with nothing written anywhere else. The state is taken as a gesture
ends and as a window closes, never on a timer.

**Consequences.** A project opened where none of its state was kept (on
another machine, in a page whose storage never held it) opens with the
application's layer of that machine and the views its documents carry,
as the field applies the local last view to a project made elsewhere; a
document the kept state names that is gone is left out of what reopens,
and said. `remember` is the prop's name because `keep` was already the
post element's. A redefinition of a window keeps what its widgets are
now, so a client's own redraw does not undo a hand's fold.

## A file another program changed is read again when the window comes back (2026-12-06)

**Context.** Every window looked at its files when it came back and said
which had changed, and a save over a changed one asked; but the window went
on showing what it had read, even with no edit of its own, until it was
closed and opened again. The field does otherwise. A code editor reads a
file with nothing unsaved again by itself and keeps its undo across the
reload, and one reads it again when its window gets the focus, asks
(keep it, or load the file) when the buffer is modified, and can make the
reload undoable; a multitrack program reads its media again when it is
made active. An audio editor that does not look at all leaves a take
showing samples no longer there.

**Decision.** One rule, `on_disk::back`, for the five editors and the code
editor: when the window comes back, a file whose document has nothing
unsaved is read again by the window's own open of it, and said; the first
with unsaved work asks `on_disk::CHANGED` (Read again, Save as..., Cancel);
the files gone are asked about together (`on_disk::GONE_FILES`, below); a
window asking something else only says. An editor's part
is `Converse::unsaved_in`, `read_changed` and `ask_on_disk`: the audio
editor closes and opens the file again among its others, and asks only of
the file in view. Nothing watches the disk while the window is in front:
looking when it comes back costs nothing at rest, which a watch does not,
and a page's storage has no watch to give.

**Consequences.** An application's file read again is an open: a new
history, the one before it let go, as any change of document. The code
editor's is a step of its history (the `code` element's `read_again`, only
what differs replaced), so an undo takes it back to the window's text, which
is then unsaved again: the code element holds its history itself and the
field keeps it. A change made while a window stays in front (a script that
writes the file the code editor shows) is seen when the window is left and
comes back.

**A file gone (2026-12-31).** It was only said, and an audio editor could not
be used with it: what it plays is read from the file. The question is Save or
Ignore, with nothing lost by either. A document is written again from what the
window holds. A take is not held in memory, so its file is **kept open** from
the moment it is read (`platform::files::Kept`): a system keeps what an open
file holds after its name is gone, and it costs one handle for each file
open, where a copy would cost the size of the take. With nothing unsaved it is
put back byte for byte with its own date, so nothing measured of it is measured
again; with changes, what it held goes to the working folder first and the
take is rendered over it, so an undo past the save still reads it. Ignored, it
goes to the working folder too: an edit is a render of what the take reads,
and one of a file that is not there would be of silence. A page's
storage reads a file by its name and keeps nothing of one that is gone, so
there a Save of a take says that it cannot be had.

## A project is open in one program at a time (2026-12-06)

**Context.** The project's layer is written by whichever program has the
project open, and two programs (two code editors, an editor and a
standalone host) can be started over the same folder. Each would keep its
own windows, files and views as the project's, and the last to write
would win; and the two would hold the same documents open, each with its
own edits and its own history of them.

**Decision.** A project is open in one program at a time, as a code
editor holds a folder: opening one that another program has open brings
that program's window to the front instead of opening it twice. Editing
one document from two places at once needs the infrastructure of
collaborative editing, which the project does not build, so there is
nothing a second instance over the same project could do well.

**This is not a hold on the files.** A project is a folder, and any other
program may change what is in it while it is open, as any program may
change a file outside one. That is what `clausters_apps::on_disk` is for
("A save over a file that would lose something asks, and a MIDI file is
merged"): a window that comes back says which of its files another
program changed or removed, and a save over a changed file asks before it
loses the change. The folder's tree is listed again rather than watched
("The project's folder is listed again, not watched, and the disk keeps
what is in it").

**Consequences.** The stores are still shared by every program on the
machine, since each keeps several projects and every program its own
windows: like the list of recent files, each reads its file again before
it reads an entry or lays a window out, and a write lays only what its
program changed over what the file holds then.

The hold is the operating system's, never a mark the program writes and
must remember to take away: a file of the data directory kept locked
while the program is in the project, which the system lets go of however
the process ends, so a holder that crashed holds nothing; in a page, a
lock of the browser's, which a closed tab lets go of. Beside the lock the
holder writes a loopback port, and a program refused sends it one
datagram that brings its window forward; the thread that waits on it
costs nothing at rest. A tab is asked over a channel between the tabs,
and the browser alone decides whether the tab itself is shown.

Only a host that keeps what a project was left as holds it: a headless
one, which is a script's, holds nothing. The code editor started in a
project another program holds brings that one forward and ends, as a
second instance of a code editor does, unless the project was only the
one its last run was in, and then it starts in none; a standalone host
ends with the reason. A running host asked to go to it stays where it
is and answers why.

## An application's file has an extension of its own (2026-12-06)

**Context.** The multitrack's file and the roll's sequence of events were
both `.json`, told apart only by the `metadata` inside. Open Recent filters by
extension, so the multitrack and the roll listed every JSON a program had
opened (`clausters-project.json`, a configuration, a file of the code
editor), and a reader that took a file without metadata as the multitrack's
opened the project's marker as an empty multitrack, under its name.

**Decision** (the user's).

- **Each application's file has an extension of its own**, its contents still
  JSON in the envelope every application's file is: `.clmt` for a multitrack,
  `.clseq` for a sequence of events. A dialog, Open Recent and the desktop
  tell them from any other JSON, and the code editor opens each in its
  application by its name, as it opens a sound file or a score; a `.json` is
  text.
- **The metadata stays, as what the application checks**, and it has no
  default: a file that names no application is no application's, and every
  reader refuses it as it refuses one that names another.
- **No file written before is read.** The project is before 1.0: a `.json`
  multitrack or sequence is not opened by its application, and one without
  metadata is refused.
- `clausters-project.json` keeps its name: it is a folder's marker, read by
  name, and no application opens it.

## A region's stretch is a way of reading it, in the core (2026-12-10)

**Context.** The milestone that brought a region's time stretch and pitch
shift asked for two tiers, a real-time one for what plays and an offline one
for a render, "implemented in the server, the one place audio is
processed". By then a region was no longer read by the server: since the
second turn an editing application reads its takes itself, a region through
the core's arithmetic (`clausters_core::takes::regions`) in the
application's take reader, and the server plays the frames it is handed --
live and in a render alike.

**Decision.**

- **The tiers are the core's** (`clausters_core::dsp::stretch`), and a
  region whose pitch is not its speed is read through one of them by the
  same reader that reads every region, natively and in a page. The server
  gains nothing; a UGen over the tiers is a Future direction of its plan,
  for a signal it does not hold whole.
- **Which tier is the reader's**, named by the list it reads
  (`PlacedList::tier`): a playback reads in real time, a render as its form
  asks (`Render::tier`, real time by default, so a render is what was
  heard unless asked otherwise, and then says so).
- **The real-time tier locates anywhere.** A reader serves each channel of
  a track on its own and from any frame a transport jumps to, so a tier
  whose state is a chain (a slide that follows the last, a phase that
  integrates every window) has to be planned so a frame is the same sample
  however it was reached: WSOLA's slides are planned in blocks from a fixed
  start, and planned once on the channels' sum. The offline tier keeps its
  chain, runs from the region's start, and starts again when a reader goes
  back.
- **A region read as a tape is read as before.** Neither tier touches a
  region whose pitch is its speed, so the linear reading every reader of a
  buffer makes, and everything that played, stays bit for bit.

**Consequence.** The stretch is heard wherever the multitrack is, a page
included, with no message to a server, and an offline render's tier is a
field of the render, not a second engine. A server that wants the same
shift on a live input reads the same module.

**Revised the same day, after a measure** (the user's choice). WSOLA
measured well below the vocoder for every material but a voice moved
down, and was heard so. **The real-time tier reads with the phase
vocoder** unless the multitrack asks for WSOLA, which stays as a simpler
algorithm, chosen for the whole multitrack (`Defaults::real_time_stretch`)
because its cost, about half, is a property of how many stretched boxes
play at once, not of one box. The vocoder is **one algorithm in two
variants**, and the application, the API and a render's report name them
so: the real-time variant reads through a shorter sinc and measures the
formants' envelope every fourth window; the two measure within a hair of
each other but are not the same result, so neither replaced the other.
The vocoder does not locate exactly as the grains do: a reader that
locates starts it a few windows before the frame, from a phase reset,
which is what an onset does, so a frame reached by a jump can differ from
the same frame played through. That is accepted where it happens, at a
discontinuity the transport made; what played through stays continuous.


## A parameter a curve drives is its curve's bus, held in the curve (2026-12-10)

**Context.** A track's volume could be seen in three places (the
header's dial, the mixer's fader, the curve in its lane) and moved from
two, and an effect's control in more (the effects panel, a def's own
interface, a plugin's own editor, its curve). Over a curve the dial
computed the curve from its points at the play cursor while the fader
showed the track's own value, so the two stood at 1 and 0.36; a hand on
the dial lifted the curve's map and set the port directly, which the bus
the curve writes never saw, so a second view of the same parameter could
not have followed it either. The user asked that every view of one
parameter move together, settled once in the application, and that the
design stay open to new holders, views and writers.

**Decision.** A parameter is one port of one object, named as a curve
over it names it (`clausters_document::multitrack::target::Parameter`:
the holder and the target on it). Its live value, while a curve drives
it, is **the curve's bus**: what the port is mapped to, so what is heard,
and what every view reads (`reads` on a knob, a slider and a number; the
multitrack's `reads` for a header's dial), each as a meter reads its bus,
every frame and with no message. A hand on any view **holds the curve
in its own node** (the curve def's `held` and `value`), so the bus
carries the hand's value and every other view follows; letting go gives
the bus back to the curve where it is by then. The application keeps, in
one module, which bus every view of a parameter reads and the one entry
every writer reaches, so a new view or writer names the parameter and
nothing else changes.

**Rejected.** Each view computing the curve itself (two rules for one
value, and a hand on one view invisible to the others); the owner
correcting every view each frame (a message per frame for what the
segment already holds); lifting the map while a hand holds (the bus, the
one place every view and a plugin read, would go on with the curve).

**Consequence.** A control that shows a bus takes no wheel, key or paste,
which have no let-go. *(2026-12-19: the controls no longer name a bus; the
window declares the parameter and they name it, see "The window declares
its document's parameters, and a gesture is decided as it begins".)* A view with no engine behind it shows the document's value under
the curve. A send's level, the master's volume and pan in the strips and
an effect's controls in the effects panel hold the same way, the shared
effects component told by its holder how each control is reached; a
plugin's own editor (`/plugin_edit`, whose `begin` and `end` are the same
hold) takes the same path next.


## A switch over a curve latches until the transport stops (2026-12-10)

**Context.** A hand holds a continuous parameter a curve drives for as
long as it is on the control, and letting go gives it back to the curve
("A parameter a curve drives is its curve's bus, held in the curve"). A
switch has no such span: a mute, an effect's toggle or a list of its
modes is a click, with no let-go, so a hold would never end. Set as the
document's value instead, a click on a mute over a curve changed
nothing that was heard, since the curve drives the port.

**Decision.** A switch over a curve reads its curve's bus as every view
does (`reads` on a `toggle` and a `choice`, and the multitrack's `reads`
for a header's mute), and a click on it **latches**: the curve's node
holds the new value from the click until the transport stops, and the
stop gives it back. A track whose mode writes records it as a latch's
pass, in any of its writing modes, its points steps. With the transport
stopped there is no span to latch over, and the click is refused with
the reason. This is how the field treats a switched control under
automation: it latches in every mode that writes.

**Rejected.** Writing the click into the curve at the cursor while
stopped (an edit no one asked for, from a gesture that reads as a
setting); holding until the next click (a switch left held with nothing
to show it is); setting the document's value under the curve (heard
nowhere).

**Consequence.** A `toggle` or a `choice` that reads a bus keeps the
state a click set until the bus agrees with it, or for half a second,
so the owner's answer is not drawn as a flicker and a refusal springs
back. A switch's click reaches the owner as one more hold, latched by
the holder, which knows whether the transport rolls.


## The window declares its document's parameters, and a gesture is decided as it begins (2026-12-19)

**Context.** The application kept every view of a parameter together by
correcting the widgets that showed it: each edit of a level sent the
tracks' rows, the mixer's strips and the panels, every one with its value
in it. An answer to a step the hand had already moved past carried that
value to the control under the hand; a drag of a fader left an entry of
the history for every step of it; and what each step meant (an edit, a
hold over a curve, a refusal) was asked anew, so a curve deleted under a
hold turned the rest of the drag into edits.

**Decision.** The document names its parameters as text
(`track/10/gain`), the window declares the ones it has a view of, and
every control names its parameter and states no value. The application
hears `begin`, values and `end` of a parameter whatever the view. At
`begin` it decides what the gesture is and keeps that to `end`; its
values are one entry. They are written by one small edit,
`SetParameters`, whose links are counted from where each member stood as
the gesture began. A solo and a solo safe, which are the mixer's rule and
no port, are declared the same way and written as tracks.

**Rejected.** *A separate fast road for a fader*, straight to the engine
with the document told at the end: two writers of one value, which is the
fault being removed. *Links counted from the step before*: a step the
queue drops would lose its part of a relative move, and a member stopped
at the end of its range would never come back. *The host minting the ids*:
the application's parameters change with its document, on a thread of its
own, so it has a range of the ids' space past the window's.

**Consequence.** A correction says what is a widget's own (a label, an
option, whether it is enabled) and never a value that a parameter has,
which `no_correction_states_the_value_of_a_control_that_shows_a_parameter`
reads off a window.

## An edit says what it reaches, and a curve's table is kept by what it was made of (2026-12-19)

**Context.** Every edit of the multitrack made everything again: the
picture of every box twice, the whole document written as JSON and read
back, each track's regions read, and the plan with every curve tabulated,
whose samples were then compared with what played to find that a fader
had moved. Over a few curves that was most of a fader's step, at every
step a hand made.

**Decision.** The plan stays a pure function of the multitrack, and the
tables of the plan before are an argument of it (`tables::Tables`): one is
given again when it would be made of the same things, its points, its
origin, its rate and, for a VCA's product or a region's gain under its
mute, the tables it is made from. Tables are shared, and compared by that
and never sample by sample. Beside it, the intent says what it reaches
(`reach::Reach`), and the window is corrected, and the engine handed,
that and no more. An intent with no answer of its own reaches everything.

**Rejected.** *A value sent to the engine as its set, around the plan*: a
second road to the same number, which the plan would have to be told of.
*A hash of the inputs as the key*: two curves could share one, and the
points are there to be compared. *Finding what moved by comparing the
pictures*: they have to be built to be compared, which is the cost.

**Consequence.** A prop of the picture that comes to depend on a value has
to be in what the value reaches: the test
`what_a_value_reaches_is_all_the_window_is_told` lays each answer over the
picture before it and expects the picture after.

## A step of a gesture is stated over what the gesture found (2026-12-19)

**Context.** A field of the inspector writes on every box held, and what it
writes may do more than itself: a box moved over another cuts it, or crosses
fades with it. Each step of a drag was an edit of what the step before
left, so a box dragged past another left it cut, and each was an entry
of the history, so one drag took as many undos as it had steps.

**Decision.** The gesture keeps the document as its first value found it, and
each step is what the value makes of *that*, written as the difference
from what is there now. The steps are one entry: a step that continues a
gesture (`Entry::of_gesture`) goes on with the last legs of its entry where it
touches the same things, and adds its legs where it touches others. What
anything else edits meanwhile ends that entry, and the gesture counts from
what it left (`Editing::interrupt`, at the one door of the history), so the
other edit is never written over.

**Rejected.** *Restating the whole gesture at each step, the entry replaced*:
its way back would pass a state saved in the middle of it. *Writing only as
the hand lets go*: a fader is heard while it moves, and a field is a fader.

## A join renders a box no part can say, as that box read its window (2026-12-11)

**Context.** A join of boxes that are not one run of one source mints a
source of parts (`Location::Segments`), and a part reads a span of a take
forwards, at the take's own speed. A box read backwards had no span to
name, so the join refused it; a box at another playrate was joined as if it
read its source at the take's speed, and was heard faster or slower than
it played. The behaviour table had settled that a join of regions that
disagree keeps the first's value of every property and never renders,
leaving the render to a glue. The field's editors agree on the material
underneath: a reversed piece is reversed samples by the time anything joins
it, whether the join renders a new file or gathers spans of what was
already rendered, and none keeps a part read backwards inside a join.

**Decision** (the user's, for the reversed box: the engine renders it).

- **A box whose reading no part can say is rendered first**: read
  backwards, at a playrate other than one, or around a loop. It is
  rendered alone, as it reads its window (its direction, its speed, its
  wrap), dry (`Tap::Source`), into the multitrack's folder, and its part is
  that render from its zero for as long as the box shows
  (`render::for_join`). Every other box is a span of its take as before, so
  the parts' format, `file::Part`, and the clients' segments are unchanged.
- **The join is checked whole before anything is rendered**
  (`picture::join_renders` reads it once with a stand-in for each render),
  and lands, once the files are written, as one entry of the history; it
  lands only over the boxes it rendered as they were.
- **What the joined region carries over every part stays the first's**:
  its transposition, its formants and its matrix, as every other property
  of a join. A render takes none of them, so they are not applied twice.
  The joined region reads its minted source forwards.
- **The halves of a cut are one run in any direction and at any speed**:
  a box reads on from the one before it when its window starts where the
  other's stopped at their shared signed rate, so a cut of a reversed or
  stretched box put back is the window it was, and nothing is rendered.

**Consequence.** A join no longer refuses a reversed or looping box, and
no longer changes the speed of a box at another playrate. It writes files,
so it needs the multitrack's folder and takes as long as the render; a
caller that renders nothing (the reading of a report alone) still refuses
it and says so. A glue stays the verb that renders what is heard.


## A file's time stamp counts from midnight (2026-12-11)

**Context.** A spot to the original time puts a region where its material
was recorded, by its source's time stamp. Nothing wrote one: the only file
that says when it was recorded, a Broadcast Wave, says it as a time of day
(its `bext` time reference, frames since midnight), and a multitrack has no
start time to place a time of day against. The field's editors all have
one, a session start or a project's time offset, and all default it to
midnight, so a file recorded at ten in the morning spots ten hours in.

**Decision.** A multitrack's zero is midnight, as the field's default, and
an import reads a Broadcast Wave's time reference as the take's stamp, its
frames over the file's rate. A start time of a multitrack's own is not
added: nothing else reads one, and adding it is the first thing a session
that does is free to do, with the stamp minus it as the position.

**Consequence.** Spot to the original time works on every Broadcast Wave
imported; a file with no `bext` chunk has no stamp, as before.


## A plugin's state is read at a save and a render, and given to a node once (2026-12-11)

**Context.** A hosted plugin keeps what its controls do not say (a preset
it loaded, a setting with no parameter) inside itself, where only its own
editor moves it and no notification says it moved. The server reads it
(`/plugin_saveState`, asynchronous, from the plugin's host process) and
loads it (`/plugin_loadState`), and an offline render makes every plugin
in the state its def's reference states. The field's editors ask each
plugin for its state when the project is written, give it back when the
project opens, and render what is heard.

**Decision.**

- **The state is read before each save and each render**, from every node
  that plays an effect, into the effect (`Effect::state`, the instance's;
  the reference's `state` stays its def's). The application's engine waits
  for the answer, two seconds at most; a plugin that does not answer, or a
  capture refused while a load is pending, leaves the effect what it had.
- **A read is no edit.** It moves no version, adds no entry of the history
  and leaves nothing unsaved: the state moved inside the plugin, where no
  hand of the multitrack's was, and is only read when it is needed.
- **A node is given the effect's state the first time it is seen**, and
  never again: a node made when the multitrack opens plays the state the
  file kept, and a node seen before keeps its own, which is newer than the
  document's until the next save reads it. An undo that brings back an
  effect's older state therefore does not reach a plugin that is playing.
- **A render plays each state through a def of its own**, made from the
  effect's reference in that state, one def per state, since an offline
  plugin cannot load a state after it is made.

**Consequence.** What a hand sets in a plugin's own editor is saved with
the multitrack, heard in its renders and there again when it opens; a save
of a multitrack with plugins waits for each of them to answer.


## A master wider than the device is folded down to it, and only what is heard (2026-12-11)

**Context.** The master writes its channels to the engine's outputs from
the first, and the application's engine opens the machine's device at its
default width, so a 5.1 master on a stereo device sounded its left and
right and lost the rest. Two answers were open: fold the master down to the
device, or open the engine as wide as the master. The field's editors fold:
an output bus wider than the output path it is mapped to is folded down to
it by the mixing preferences' coefficients, without changing the session's
routing, and the mix itself keeps its width.

**Decision.**

- **The playback is told how many outputs it plays through**
  (`MultitrackPlayback::set_outputs`, from `HeldEngine::outputs`, the
  device's width), and a master wider than that writes a bus of its own,
  which a route by the standard downmix table (`mixer::route_def`, the one
  a track's way into a narrower master uses) reads after the multitrack and
  writes to the outputs. Where each channel of the master goes is a port of
  its graph (`mixer::dest_port`), so `defs_for` and its bindings are
  unchanged.
- **Only what is heard is folded.** The master, its meters, its loudness
  and a render keep every channel: a render states no outputs and writes
  them all. The engine is not opened again for one window, since every open
  application and every client shares it.

**Consequence.** A surround mix is heard whole on a stereo device, as a
downmix, and written whole. Choosing the device's width where the
application chooses its device is a separate matter, and needs nothing of
this.


## A folder contains, a bus track sums, a link shares (2026-12-11)

**Context.** The multitrack had three structures a reader could take for
one another: `make_folder` made a track that held others and summed them
through a bus of its own; the mixer's *Groups* tab made link sets, which
share faders, mutes and edits and carry no signal; and a console's word
for the channel where tracks are summed is also "group". A reader could
not tell what a folder was for beside the groups, could not make one
empty, and could not put a track in one afterwards. The word "group" names
two relations in the field's editors: in one it is the summing channel and
a folder may turn one on, in the others it is the linking of controls, and
the sum is a bus fed by sends or a folder that routes.

**Decision.** Three relations, each with one name, as the document already
separates them (`routing`'s feed, containment and output; `links`):

- **A bus track sums and processes**: a track fed by a bus. It is the
  console's group channel, and it is made with `add_bus` or from a send.
- **A folder contains**: it shows, hides, mutes, solos and selects the
  tracks it holds, and they go in and out of it at any time. **Its sum is
  a switch on it**, off by default: on, the folder is the bus track of the
  children that name no output; off, it is no strip at all. One structure
  with a switch keeps both uses the field has (an organizing folder and a
  routing one) without two kinds of track, and turning it on or off keeps
  the tracks where they are.
- **A link shares** attributes between tracks and carries no signal: the
  edit and mix link sets, the VCA, the quick link. The window and the
  clients call it a link, as the structure is called, and never a group;
  "group" is left for the server's node groups and for a region group
  (regions selected and edited as one), which name structures of their
  own.

**Consequence.** A folder can be made empty, filled and emptied, and
summed or not, by a hand and by a script; a track's mute and solo are
reached by its folder's through the routing's rule, never copied onto its
own toggles. The mixer's *Groups* tab and its verbs take the name *Links*.
The milestones are the apps plan's "Folders and links: the multitrack's
containment and grouping, defined".

## A group sums, a folder only holds (2026-12-12)

**Context.** The decision above named the container that may sum a
folder, its sum a switch off by default, and kept "group" for node groups
and region groups. Using it, the user found the summing container is the
one wanted by default, and that "group" is the word for it once a link
set no longer takes it: the field's editors call a track that sums the
tracks it holds a group (or a folder whose parent send is on), and a
nested one a submix. The routing panel also showed every track going to
the master after its group summed it, since it read the output a track
names and not where it is heard.

**Decision.** The container is one structure, `Track::folder` with its
`route_children`, named by its state:

- **A group** holds tracks and sums them through a bus of its own. It is
  what is made by default (Track > New group, `make_group`), and groups
  nest: a group inside a group is a submix summed into it.
- **A folder** is a group that does not sum: it only holds its tracks and
  has no strip (`make_folder`).
- **One becomes the other** (`folder_sum`, *Convert to Folder* and
  *Convert to Group*), the tracks staying where they are. The verbs that
  address either keep the structure's word (`set_folder`, `folder_sum`).
- **Where a dragged track lands is said by the rows around it**
  (`routing::contain_by_place`): right under a group's header, or between
  two of its tracks, it goes in; after a group's last track, or at the end
  of the stack, it comes out, taking the group of the row below it. The
  rule of the day before, the group of the row above, put a track or a
  group dropped after a group's last track inside that group, so a group
  dragged to the empty space under the stack went into the last group,
  out of sight when that one was folded.
- **Where a track is heard is what the routing shows**
  (`routing::output_of`): a track a group sums shows the group's bus as
  its output, lit in the grid; it is sent to the master by leaving the
  group, and the grid refuses a press that would say otherwise. A track's
  sends to other buses are its own, in a group or not.

"Group" now names three structures, each said whole where the context does
not settle it: a server's node group, a region group (regions edited as
one), and a group of tracks.

**Consequence.** A track that a group sums cannot be sent to the master
while staying in it: the document's `output: None` means the parent, and
the master has no bus id to name. Turning a track's parent send off is a
design of its own, written in the apps plan's "Future directions" ("A
track's send to its parent, turned off").

## The master's loudness is measured by its width, and a pass at a time (2026-12-24)

**Context.** The master's loudness was a pair's, momentary and short-term. A
wider master needs its layout's weights, which the multitrack does not state,
and the integrated loudness and the range need to know where a programme
begins.

**Decision.**

- **The layout is read off the width**, by the table the audio editor's
  loudness already uses (`channel_weight`): the project's channel order is
  the field's for every width it names, the downmix reads the width the same
  way, and a layout stated beside a width would be a second answer to one
  question. The seventh and eighth channels are a 7.1's rears, at 1.
- **A programme is a pass**: the integrated reading and the range start again
  as a play begins one, by a trigger the play sends before it rolls, and a pass
  resumed after a pause goes on with them. They take only what sounds while the
  transport's declick is above zero: the three seconds after a stop are windows
  of part audio and part silence, over the absolute gate, and took the range
  from 1.5 to 5.9 LU with nothing playing. No hand resets them and no window
  asks for them at the end: they are read as they go, like the rest.
- **One UGen, one reading each** (`Lufs`, its channels a list): the four are
  four meters over one signal rather than one node with four outputs, which
  no UGen has. The two that walk a histogram do it once per 100 ms.

## A track's output is one choice, its parent among them (2026-12-24)

**Context.** A track a group sums could stop feeding the group only by
leaving it, and a track could not be heard by its sends alone. Editors
answer it in one of two ways: a switch for the send to the parent beside the
sends, or an output that lists every place a track may go. The document had
the second already, with its parent as the value not said.

**Decision.** `Track::output` is one of four (`routing::Output`): the
**parent** (the group that sums it, else the master), the **master**, a
**bus**, or **none**. There is no switch beside it, since "the parent, turned
off" and "no output" would be two ways to write one state, and a switch off
under an output that names a bus would say nothing.

- **The parent is told as what it is.** The strip's choice lists it first,
  by the group's name or as the master, and the master again only where it is
  not the parent. What is stored is the relation, so a track dragged into a
  group follows it.
- **No press of the routing grid is refused any more.** The cell a track's
  output lights, turned off, leaves it at none; its group's, turned on,
  brings the parent back.
- **A solo follows the signal**: a track with no output reaches what its
  sends reach, and nothing else.
- **It is written as it was**: the parent as nothing and a bus as its id, so
  a file from before reads as it did; the two new ones are `"master"` and
  `"none"`.

This replaces what the decision above says of a track its group sums: it is
sent to the master by its output, and stays in the group.

## A group is frozen by the tracks it holds (2026-12-12)

**Context.** Freezing moved from a toggle on every header to a track's
menu, with **Freeze** and **Unfreeze** as two actions, and the user asked
for it on groups and folders too. A freeze renders one track after its
effects and plays it from that render; a group's own lane plays nothing,
and a folder has no strip at all.

**Decision.** A group's or a folder's **Freeze** freezes every track it
holds, at any depth, that plays something and is not frozen yet, each its
own render, landed as one edit (`render::to_freeze`, `render::frozen`
over a list); its **Unfreeze** unfreezes every frozen track it holds. The
group's own effects and fader stay live. The menu offers each action only
where there is something to do, so a group holding one frozen track and
one that is not offers both. A script's `freeze(group)` asks the same.

**Why not the group's sum.** Rendering a group's bus and silencing what
it holds while frozen is a different feature: the held tracks would stop
being heard through their own strips, a send from one of them would have
to be rendered or refused, and unfreezing would have to give each back.
Freezing what it holds keeps every track's routing as it is and reuses
the one freeze there is.

## A sequence has no version of its own, and a page follows it by the windows' (2026-12-20)

**Context.** A page of the web client holds a copy of the sequence a window
has open, and changes it before the window does. Two copies that take the same
changes by the same function stay equal, so the copy has to be read again only
where the window took something else in between. A multitrack answers that with
its `version`, which each edit moves in both copies.

**Decision.** A sequence gains no version. A change asked of its handle
`versioned` is answered with the version of the editing context before it and
after it, and the page keeps the version its copy is at.

**Why not one in the sequence.** What puts an edit of a sequence back may be
the sequence as it was, whole (`EventsIntent::Restore`, where an edit changed
most of it), so a version it held would go back with that undo and name two
different sequences. It would also be written in every file and clip that holds one, and make two equal sequences
differ where they are compared (what is unsaved, what an edit changed). And a
sequence is changed by more roads than one: an edit, a page written back, a
step, a file opened. Each already moves the context's version.

**Consequence.** The context's version moves for any window, so a change in
another one between two changes of the page's makes it read the sequence
once more than it needed. It is never read less than it needs.

## What an edit of a sequence changed is compared, not declared (2026-12-20)

**Context.** An edit of one note cost its whole sequence: its inverse was the
sequence as it was, its window was corrected with every list of the roll, and a
step drew every window again. An edit of a multitrack declares what it reaches
(`Reach`), and the same was the shape to follow here.

**Decision.** An edit of a sequence declares nothing. Its inverse is the
difference between the sequence before and after it (`events::amend`), which is
an edit of the same vocabulary; and a roll is told the lists that differ from
the ones its window has.

**Why.** What a multitrack's edit saves by declaring is making the plan and the
picture, which cost far more than the edit. A roll's picture is read off the
sequence in one pass, so reading it and comparing costs what knowing would, and
one note reaches others by too many roads to state per edit: a join ends another
note, a curve's lines follow the notes a bend falls on, two notes that start
together change the order every list by place is in. A declaration is also a
second statement of what an edit does, which every new edit has to keep true; a
difference is true by construction, and of any edit, a page written back or a
script's among them.

**What it needs.** The editor keeps what its window shows, and a hand's report
is written into it before the comparison, since the roll goes on drawing what
the hand left. Two numbers are alike within a thousandth of a sample.

**Consequence.** Making the picture still reads every note, and so does placing
the notes for what plays them. Both grow with the sequence, at a fraction of
what they were. What plays it is given the difference too (`/lane_amend`), found
the same way: `clausters_core::events::event_lane::EventLaneData::amend`
compares what the lane holds with what it is to hold, and names the notes that
differ by an id that is the lane's and nobody else's.

## A field over several things says how far they are moved (2026-12-23)

**Context.** An inspector over several boxes or notes has one field for each
parameter. Where they differed it showed the first one's value, its label
saying `varies`: the multitrack's added what that value moved to every box, and
the roll's wrote it on every note, so a step of the pitch of a chord left one
pitch.

**Decision.** A field never shows the value of one of the things as if it were
all's. Where they differ it is **how far all of them are moved** (`+0`,
the `change` prop of a `number`), and with the switch *Relative* off it shows
none (`--`, `mixed`) and the value typed is every one's. Things that share a
value show it either way. **They stop together**, at the first one that reaches
its limit, so what is between them stays. The amount counts from where they
were when they were held, until something else moves them.

**Why the amount stays** in the field and does not go back to none after each
step: it is then a value as any parameter's is, stated and answered whole, so
two notches of a wheel that cross the answer to the first land where they
should, and `+0` typed puts them back.

*The alternative, the first one's value in another color*, as the field's
programs do: it is still read as the value of all of them, and it depends on
which thing is first, which nothing on the screen says.

*The alternative, each stopped at its own limit*: the loudest notes come
together at the top, and going back down does not give the phrase back.

**Consequence.** To take one of several to a place, it is held alone. Seconds
are what boxes move by, whatever the tempo under each, and beats are what notes
move by, since each is what its structure is placed in.

## A track's instrument is an effect of id 0, and a plugin is one node of the track (2026-12-24)

What plays a track's notes was a def's name, which holds no value and cannot
say how a plugin's def is made again.

**Decision.** `Track::instrument` is an `Effect`, the same structure the
chain holds, with the id `0`, which no effect of a chain has. It is written as
the def's name while it is nothing more. So its values, a plugin's reference
and state, the panel that edits it, a plugin's own editor and the parameters
are the chain's own, reached by the pair of the track and the id, and none was
written a second time.

**It plays the notes that name none, and `"default"` is none.** The core
reads a note with no instrument as the default's, and a client writes that name
in every event it makes, so a note that says it chose nothing.

**A synth's def is made for each note and a plugin is one node.** A def for a
note takes the track's values where the note does not say them, never its
pitch, level, gate or bus. A plugin plays many notes at once in one instance:
the node writes a bus of its own, and the track reads it through a strip in
the slot a track fed by a bus uses, before its effects.

**Consequence.** A box's own strip (its level, its fades, its effects) does
not reach a plugin's notes, since every box's go into the one node; a muted
box gives it none. A note's own controls do not reach it either: a plugin's
controls are the instance's.

*The alternative, an instance of the plugin for each box*, would keep the
box's strip, and is a sampler loaded once per box, with notes that cannot join
over a cut and an editor that opens one of them.

*The alternative, the instrument as the chain's first effect*, needs a chain
that knows one of its places is not an insert: it cannot be bypassed, moved
or copied with the others, and it reads nothing.

## A group's sum is measured when it is asked, and dropped by the edit that changes it (2026-12-24)

**Decision.** The sum on a group's row is drawn from the boxes' peaks, added,
until a hand measures it (`measure_sum`): then what reaches the group is
rendered once, offline, to a file of the window's working folder, and the row
draws that take. It is drawn while `render::measured` over the multitrack gives
the job it was rendered from, compared whole; an edit that changes the job
hides it, and its undo shows it again.

**Why rendered, and not measured as the group plays.** A measure taken in play
covers what was played, so the row would be part one thing and part the other,
and would have to forget the span each edit touches. It would also hold a
recorder on every group while the multitrack plays, for a picture few look at.
The render is the one the freeze and the stems already use, with the same defs
and the same plan the multitrack plays with.

**Why on request, and not after every edit.** A render of a long group is
seconds of every core, and an edit lands several times a minute. The added peaks
cost nothing and are right where nothing but levels stands between a box and
the group, so they are what is shown until someone asks for the mix.

**Why comparing jobs.** The alternative is a list of the edits that change a sum,
which is one more rule to keep in step with the plan. The job already leaves out
what the sum does not depend on, so equal jobs are equal sums.

**Which view a row shows is the window's**, as the waveform and the spectrogram
of a take are. A group opens on its sum and a folder on its minimap.

## A track hidden is the document's, and is out of sight in every view (2026-12-24)

**Decision.** `Track::hidden` is a field of the document, an entry of the
history when it changes. A track hidden, and what it holds at any depth, takes
no row in the stack and no strip in the mixer, in every window over the
multitrack (`routing::out_of_sight`). It sounds as it did. The list of the
tracks (View > Tracks) keeps every row, dimmed where the track is out of sight.

**Why the document's.** A fold is the window's, since a folder folded still
shows its row and is opened where it was shut. A track hidden leaves nothing in
the stack to press, and what a person put out of sight in a long multitrack is
part of reopening it as they left it, which is why `Automation::visible` is
recorded too. A hide kept by the window would also be lost with the window, and
not undone.

**Why one state and not one for each view.** A row hidden with its strip shown,
or the reverse, needs two checks, a rule to keep them in step and a word for
when they are not, for a use nobody has asked for. The mixer already leaves out
what has no strip.

**What was left out.** Sets of shown tracks kept by name: a folder already names
a set and is hidden whole by one check.

## A state of the history is reached in one step, by how many entries are done there (2026-12-24)

A list of the history is only worth having if a click on it is one act: ten
undos in a row are ten turns, ten pictures and ten changes of what sounds.

**The walk is a direction like the other two.** `Direction::To(n)` is a state,
and a state is how many entries are done there, so it names the one before
every entry too and stays true while nothing is recorded. The walk joins what
each entry between hands back, per structure and in the order the walk meets
them, and everything that carried out an undo carries it out: the applications'
turns, the audio editor's prepared writes, the rule that a step is whole on
every structure or on none. Only the way back from a refusal changed: it was
the opposite direction, which after several entries is another place, and is
now the state the walk left.

**The list is the order's, not the document's.** What a window lists is what
its own undo walks, so two windows over one history show one list, and an order
over several documents is one list with a column that says which each entry
changed. A list of one document out of a shared order would offer states the
order cannot reach without moving the others.

**The context fills it and no application does.** An editor does not know the
history it is recorded in, and a panel that asked for it would hold a second
copy. An application composes the panel and says whether it is shown; the
context gives the rows, told as a window's title and its actions are, when they
moved, to every window over the order.

**Consequence.** An entry's label is read one under the other, so it says what
was done and not what was written: the edits that state a list whole (a lane's
regions, the tracks, a sequence's events) are named by comparing the list with
what it was.

## A file is heard on the applications' engine, and follows no tempo (2026-12-24)

A file dialog plays the sound file selected in it, and any window may have
one: an application's, a script's, the code editor's. **The applications'
engine plays it in all of them.** The other candidates were the server a
script plays on, which may be on another machine, where the path names
nothing or another file, and may not run at all; and the host's take monitor,
which plays a buffer a window draws, so the whole file would be loaded into a
server first. The applications' engine is in the host's process, opens on
demand, and reads a file from disk at its own rate through the audio editor's
reader, so the listening is that playback on one more transport and nothing
new plays. A dialog asks a file's header through it too, off the host's
thread, since a file that states no length is decoded whole to know it.

**It follows no tempo.** A sound file rarely says its own, and stretching it to
the multitrack's needs one: a tempo guessed would change the sound the reader
is trying to judge. A region placed in the multitrack has the stretch, with
its tempo said or measured.

**What sounds is what is selected.** Playing the next file on its own as the
selection moves was left out: a selection made to open a file would sound.

## An effect listens to a bus, and a track feeds it before its fader (2026-12-24)

An effect with a second input of audio names a **bus** of the session
(`Effect::sidechain`), and a track reaches it by a send, as it reaches any bus.
The other design was a send whose destination is an effect. It would have made
a second kind of destination, for the grid, the strips and the server's order
to know, and one effect fed by two tracks would have needed a sum of its own; a
bus already has all of it. The order is the server's too: a track that writes a
bus runs before the one that reads it, and a cycle is a block of feedback, as
any other routing's.

**The panel offers tracks as well as buses**, since a track is what a hand looks
for. Choosing one sends it to a bus of its own that no track is fed by, or to
one it is sent to already, in the same entry of the history.

**That send is before the fader**, where a new send is after it. What the
effect listens to is then not changed by the fader, the mute or a solo of
another track, which are said about what is heard: a track kept silent to
drive a compressor is an ordinary use, and soloing the track that is lowered
would otherwise raise it.

**With no bus named an effect listens to what it is given**, so a compressor
with a sidechain works as one without. A plugin is told its port is not
connected instead, which it knows and answers by its own rule.

**A bus of another width is folded beside the effect**, by the project's
downmix scaled back by what it sums: a detector fed a stereo pair with the same
signal on both sides would otherwise read it 6 dB over its level, and its
threshold would mean something else by the width of what feeds it.

**Consequence.** A render of one track alone (a freeze, a region in place)
keeps the tracks that reach its sidechains, writing those buses and nothing
else (`routing::reaching`); it left every other track out before.

## A tempo is written at a beat and a meter at a bar, in a panel (2026-12-24)

**A panel and not a row of the ruler.** The ruler already shows what the maps
say, its bars and its beats, and the transport shows the tempo and the meter at
the play cursor. What was missing is the list of the changes and the fields of
one, a number, a note value and a switch, which a strip a few pixels tall has no
room for. The multitrack and the roll compose one panel, so a change is made in
one way in both.

**A meter goes to the start of its bar, and the ones after it stay on their
bars.** A page has no meter inside a bar, and a person who makes the first eight
bars 3/4 expects the change of bar nine to go on being at bar nine. A tempo is a
place in the music rather than in the count, so its changes stay on their beats.
A multitrack's meter map may still say a change inside a bar, which a script or a
file can write: it goes on cutting that bar short.

**A roll's meters are its page's grid** (`notation.grid.meters`), by measure, so
the bars of the roll and the measures of a page read from it are one list. A
sequence written as notation refuses a meter from the roll: its notes are spelled
in its bars, and the score editor's verb writes them again.

**A roll has no option for its tempo.** An `edit` that named one would be a second
tempo beside the one the sequence holds; the window's verbs change that one. A
sequence that states none plays at a beat a second, and the panel says so in a
dimmed row.

**The page prints only the tempo marks written on it.** The map is how the
sequence is played, with ramps and values no mark says.

## A recording is lane messages at one sample, and lands by what the device states (2026-12-24)

**The files begin on the transport's lane.** Each armed track's file is a synth
whose message the transport's lane carries at the sample the recording starts,
so every file of a pass has the same first frame and a pass already rolling is
recorded without stopping it. Files begun by a bundle from the application would
start on whichever block it reached.

**The shift is read, never written.** The device's two callbacks say when a
sample is heard and when a sound was captured, and their sum is how much later
the regions read their files. The file keeps all that came in, so a device that
states its latency wrong is mended by slipping the box. A page adds what its
audio context and its microphone state.

**Files run past the end.** What was played in the last moments is still on its
way in when the transport stops, so the files run on for the round trip and a
quarter of a second, and are closed then. A file freed at the stop loses the end
of the take.

**An input is heard past the strip.** Sent through the track's effects it would
be metered, soloed and rendered as something the track holds, and heard later by
every effect with a latency. It takes the track's level and pan and goes to the
device, as the metronome does.

**The inputs' group stands after the tracks'.** Both write an armed track's
meter, and while it records the strip has silence to say: what comes in is
written last.

## A recording into a roll is an edit of its sequence (2026-12-24)

**What is played is added to the sequence, as one entry of its history.** A
track gets a file because its boxes are windows onto one, and the earlier take
stays in its lane. A roll has no lanes: opening the recorded file in place of
its sequence would lose what the sequence held, its instruments and its
curves, and would leave the other windows over the same sequence, a page or a
multitrack's box, on a document nobody edits. An edit reaches all of them and
one undo takes it back.

**Each pass of a loop adds to the ones before**, where a track keeps them
apart: a figure is built up a voice at a time, and there is no lane to keep a
pass in. A controller is the exception. It has one value at a time, so the last
pass is written over the curve where it moved it.

**The instant is the port's.** A message is stamped in the callback that takes
it and crosses to the engine's clock, so a window that was busy drawing moves
no note. Hearing it goes through the application's thread, which plays it on
its next block.

**The port is open while something takes it, and is one.** The roll's step
entry, a track and a recording read the same device, so each message goes to
all of them. While a recording runs the roll paints nothing by itself, or each
note would be there twice.

## An edit of some channels is a render of the span, not a list per channel (2026-12-24)

**The take stays one list of parts, all its channels wide.** Working on some
channels of a take needed channels that hold different samples over one span,
and a list per channel gives that at the expense of everything that reads the
list: the reader, the peaks, the consolidation, the clipboard and the file on
disk would each align several lists whose cuts fall in different places. An
edit of chosen channels runs over the take narrowed to them, and what it made
goes over them by a render of the span, one file more, with the other channels
copied into it. The trade-off is the disk space of the span, which a mix and a
process already take.

**A cut leaves silence.** Closing the gap would move one channel against the
others, which is never what is asked of a multichannel take, so a cut and a
delete silence the span (the part's channel map, no render) and a paste goes
over what is there. Time does not move, so the markers do not either.

**Which channels are chosen is the window's**, as which are folded is: it is no
edit, and undoing one does not change it.

**Effects are heard on them alone by the order of the channels.** The slot an
effect goes in reads the first channels of the take's bus, so the chosen ones
are read onto those and sent back out where they were, while they are heard.

## A track of one or two channels is on the front pair of a wider master (2026-12-25)

**Context.** A mono track went into a master past stereo through the implicit
conversion, which copies one channel onto all: the same signal on the centre,
the surrounds and the LFE, 7.6 LU louder than in stereo, and its pan moved
nothing. A stereo track was on the first two channels.

**Decision.** A mono track is panned over the front pair by the pan law, as in
a stereo master, and the other channels are silent, for its way out, its sends
and its output to a bus. The centre was the other candidate: it would sound
from one speaker what a stereo mix has between two, and moving to a stereo
master would change the mix. A place of its own in the field needs a control
the strip does not have, and is a feature and not this rule. A strip of more
than two channels keeps no image, so its pan is dimmed.

## A play forgets the tails of the last pass, and a pause keeps them (2026-12-25)

**Context.** A stop is a pause and a locate, and a pause freezes every effect
as it was, so the echo of the bar where one stopped was heard at the start of
the next play, however long the stop lasted.

**Decision.** A pass begins from silence: before a play that is not the end of
a pause, everything the transport governs starts again on its own memory.

- **At the play and not at the stop**, since a pass also ends on its end mark
  and a pause also ends by moving the cursor, and all three are followed by a
  play.
- **The tail does not ring out after the stop.** The effects are where the
  transport freezes them, with the readers that feed them; one that rang out
  would have to run on beside a stopped timeline, and a loop's or a take's
  punch would mean something else by it.
- **An engine's command and no message**, as the cue is: only an application's
  playback asks it. A plugin gets its format's reset, on its audio thread; a
  format with none is told that processing stops and starts.

## A take played at another speed is metered as it is heard (2026-12-27)

**Context.** A file whose peaks are at -0.7 dBFS lit the clip lamps of the
audio editor by 0.5 and 2 dB when it was played at 0.5x. The speed keeps the
pitch by the phase vocoder of `clausters_core::dsp::stretch`, and the question
was whether it changes the level.

**Measured.** Two recordings of minutes, read at 0.25x, 0.5x and 2x: the RMS of
each channel stays within 0.3 dB of the take's at 0.5x and within 0.6 dB at any
speed, so there is no error of gain. The peaks move both ways, by up to 1 dB in
those recordings. The vocoder keeps the magnitude of each partial and
integrates a new phase for it, so partials that met in a peak no longer do and
others meet; a signal limited close to full scale, whose peaks were brought
down by moving exactly that sum, has the most room to rise.

**Decision.** The meter goes on reading what is heard, at any speed, and the
manual says so. The sound card is given what the meter reads, so a lamp lit
there is a true one, and the listening gain is what avoids it. Bringing the
level down on its own was the other candidate: it would play a take quieter at
0.5x than at 1x for a peak that most takes do not have, and a limiter would
change what is listened to closely. The same is so of a box stretched in the
multitrack, whose track's meter and render read the stretched samples.

## The applications' engine is booted again whole, under the same server (2026-12-27)

**Context.** The engine the applications play on ran with what the code said.
Its device, rate, period, width and threads became a reader's choice, made
while windows are open, so something had to be replaced under them.

**Decision.** Any change boots the engine again, by one path, and only the
engine: the `OscServer` over it, its segment and the `AppEngine` everybody
holds stay.

- **No field is taken without a boot, and the device half is not split from
  the computing half.** Changing a device alone could keep the graph, but the
  next device may have another rate or another width, which reach every buffer
  the graph holds, so the whole path is needed in any case. It takes about
  50 ms on a machine's device, and a shorter path beside it would be a second
  one to keep right.
- **The server is kept, and the engine is what goes.** Quitting the server
  too would drop the clients' ring, their defs and their buffers, and a
  script's session would have to be made again by whoever wrote it. A server
  tells its clients the new configuration with the reply they already read.
- **The clock goes on at the same second and not at the same sample.** What is
  written in seconds (a position, a loop, a script's clock) is then still
  true, and what is counted in samples is counted again once.
- **What played is left paused where it was.** Going on by itself would be
  heard from a place nobody chose, after a gap, perhaps on other loudspeakers.
- **A change is taken exactly or refused; at the start, what is missing gives
  way.** A reader who asks for 96 kHz and hears 48 was told nothing. One who
  starts the program with the interface unplugged wants it to open.
- **A choice is kept once it is in force**, so no file on disk asks at the
  next start for what the device already refused.

## A panned box makes a mono track play two channels (2026-12-29)

**Context.** A track is as wide as its widest box, so one of mono boxes plays
one channel and is panned into the master as a track. A pan has nowhere to go on
one channel, and the pan of a box there moved its dial and nothing else.

**Decision.** While a box heard is panned, or has a pan curve, its track plays
two channels. That box is read on one and panned by the strip's law, and the
others are read at 0.707 on both, the centre of that law.

- **The other boxes at unity on both sides**, as a mono box beside a stereo one
  is, was the short way, and turning the pan of one box would have raised all
  the others by 3 dB.
- **Dimming the pan**, as a strip past stereo does, would leave the most common
  track, of mono takes, without a pan for its boxes.
- **Into a master of one channel the track stays mono**, since the sum of its
  two sides would be 3 dB over what it was and no pan is heard there.
- A mono box beside a stereo one keeps the balance it had.

## A roll opened from a box keeps to the part the box plays (2026-12-29)

**Context.** A recording of notes under a loop is one sequence, with the passes
one after the other and a box to each, as a recording of sound is one file. The
roll of any of the boxes showed and edited every pass, with nothing that said
which one had been opened, and Quantize with nothing selected moved notes that
the box in hand does not play.

**Decision.** The roll knows the box it was opened from. It opens at the part of
the sequence that box plays, marks its ends, draws the notes out of it faint and
takes none of them, and a verb with nothing selected keeps to the part. A switch
of the window's edits the whole sequence.

- **A sequence for each pass** would have answered the loop alone. The halves of
  a box split are two windows onto one sequence too, and the recording would no
  longer be kept as it was played.
- **A note is of the part it begins in**, which is the rule a box plays by, so
  what the roll takes is what the box is heard to play.
- **One roll for a sequence.** A second box moves the open roll to its part. A
  window for each box would show one sequence twice, each with the other's notes
  faint.
- **The part is read from the multitrack each time**, and the roll keeps only
  the box's name, so a trim or an undo cannot leave it on a part the box no
  longer plays.

## The ports are open from the start, and an input is chosen by its name (2026-12-29)

**Context.** The host opened its MIDI port while a track or a roll was armed and
the microphone with the first track armed, so that a desktop did not show a
program listening that was not. A keyboard had to be wired to the port by hand,
in a patchbay, each time the port came back, and every track heard every
keyboard wired.

**Decision.** The audio device's inputs and outputs, the host's MIDI port and
the server's are opened as the program starts and stay until it quits. The host
wires every MIDI device to its port itself, and a track of notes or a roll
takes every input or the one it names.

- **On Linux the devices are wired to one port** of ALSA's sequencer, which
  says who sent each message. A connection to each device beside the port would
  have heard twice a keyboard that a hand had also wired to the port.
- **An input is a name in the file**, without the system's numbers, which change
  between two runs. One that is not connected is kept: the keyboard comes back.
- **The desktop shows that the program listens** from the start, and a headset
  that plays and records in two different modes may change its mode as its
  microphone opens. It is the price of a port that is always there to be wired.
- **A page asks as something is armed**, as before: a browser asks a person for
  the microphone and for MIDI, and a page that asks as it loads is refused.
- **A server whose port cannot open goes on without it** where nobody asked for
  one: a machine without a sequencer still plays.

## A MIDI port is of the program that takes it, and the fixed ones are preferences (2026-12-31)

**Context.** The applications shared one input port, `clausters-gui`, and the
server had one. Two programs playing into the applications could be told
apart, two streams of one could not, and nothing the applications played left
by MIDI. Ports a person makes, a port for each application and a port for each
window or track were the three ways written down.

**Decision.** A port belongs to the program that takes what comes in by it: to
the server where the server receives it, to the applications where they do and
send it on. The applications have one set for all of them, in one client,
`clausters-gui`: **fixed ports**, inputs and outputs, that the preferences
make, name and close, one of each to begin with; and **a port for each device**
each way, for as long as it is connected. A track, a box, a roll and a score
choose among them by name. This takes the place of the one port of ["The ports
are open from the start, and an input is chosen by its
name"](#the-ports-are-open-from-the-start-and-an-input-is-chosen-by-its-name-2026-12-29),
and keeps the rest of it.

- **The list is the program's and not the project's.** A port is wired in the
  machine's patchbay, which a project knows nothing of. What a file keeps is
  the name chosen, and one that is not there stays chosen.
- **Not a port for each window or track**: it comes and goes with what is
  open, and the wires made to it by hand go with it.
- **A device has its own port instead of being wired to a common one**, so a
  patchbay shows what is heard from where, and unplugging it closes that and
  nothing else.
- **An output takes the place of the instrument, box by box.** A box follows
  its track until it names its own, on a track of sound too, since what can be
  played out is asked of what the box holds and not of the track's kind.
- **The application sends, not the audio thread.** A node of the engine takes
  the notes where an instrument would, so a mute, a solo, a loop, the pedal
  and a stop are those of any note, and says them as MIDI with their sample;
  the application's thread sends each at the instant that sample is heard. A
  render has no such instant, and leaves them out.
- **A page has the browser's devices alone.** Web MIDI makes no port.

## A take's rate and depth are an edit, and a file's are its own (2026-12-31)

The engine is 32-bit float throughout and plays at its device's rate, so it was
not obvious that a sample rate or a bit depth could be changed at all. Both are
of the files a take reads, and a render writes one in any of them.

- **As an edit, the take is rendered at the new rate or in the new depth** and
  reads that file, which the engine plays as any other file. Its list says the
  rate it is counted at and the depth it was taken to, so a history holds takes
  at several rates and an undo counts each at its own.
- **As a choice of the file, the render that saves converts** and the take is
  left alone. Resampling the take inside a Save As was the other way: it puts an
  edit in the history nobody asked for, and a second save from the same take
  would start from the converted samples.
- **Both conversions happen in the render's step, after the graph**: the rate
  first and the rounding last, since a filter after a rounding undoes it.
- **The converter is not the reader that plays.** A real-time reader interpolates
  within a block's budget; a conversion of a file has none, so it takes a
  linear-phase filter with 140 dB of rejection.
- **The noise shaping is designed for each rate** from the threshold in quiet,
  by linear prediction. The published coefficient sets are for 44.1 kHz and put
  their noise elsewhere at another rate. By the same measure (the noise weighed
  by that threshold) the designed filter is heard less than those sets.
- **A render to files asks the same of its files**, from the same words
  (`kinds`), and for a folder of them the kind of file too. What lands on the
  multitrack stays in 32-bit float at the rate it plays at.
- **24 bits and more take no dither**, since a step of theirs is under the noise
  of any converter.

## A connection is a node of its destination (2027-01-01)

A track's output and its sends were nodes of the track: its graph ended in a
node as wide as the master, and each send was a slot of it that wrote the bus of
the session it went to. It is where a mixer's drawing puts them, and it cost
twice.

- **Tracks that shared a destination could not run side by side.** The engine
  runs two children of a parallel group at once only where neither writes a bus
  the other touches, and two tracks sending to one reverb both wrote its bus.
  One shared reverb, or one group, put every track in series: with twelve heavy
  tracks the audio thread went from 35 % of its period to 65 % with every worker
  idle. With the sends in a group of the bus they go into it is 34 %.
- **Another width of the master was another graph for every track**, so changing
  it made the whole multitrack again, its clips and readers included.

Weighed against it: summing in the engine (each unit onto a bus of its own,
added after the stage), which hides the cost of a bus per writer and would
apply to every graph of every program for the sake of one; and a private bus a
send, summed by its destination, which adds a bus and a node a send and gives
nothing the destination's own group does not.

- **The order is the server's**, by the buses each child of the tracks' group
  touches: a track, then the group of the bus it feeds, then the track that
  reads it. A loop opens at the read that hears the last block, which every
  track fed by a bus has.
- **The master stays outside that group**, since a stop freezes the group and
  the master has to go on running for its meter to fall.
- **The pan of a mono track is its connection's**, where there is a second
  channel to pan over. A stereo track's balance is its strip's alone; its output
  to a bus applied it again, which was a programming error and went with this.

## An effect of a chain is made, freed and placed by itself (2027-01-01)

Any change of a chain (one effect more, one less, another order) freed the whole
chain and made it again, so a reverb's tail and a delay's repeats were cut by
an equalizer put after them. The reason was the order: the effects of a chain all
read and replace one bus, so nothing but whoever makes them knows which is first;
a slot is added at the head of its graph, and an auto-sorted group refused every
move inside it.

- **The server accepts a move beside a sibling where the buses leave the order
  open**, and refuses it where they do not. The sort has always kept the order
  it finds among the units of a cycle; this is the way to say that order. A
  position given to `/graph_addSlot` was the other way, and would have left a
  reorder without one.
- **One more is inserted bypassed, put in its place and then heard**, so an
  endpoint that sends the three as messages is never heard with the effect
  where it does not go.
- **It fades in from what it is given**, over the ten milliseconds of a bypass.
  The bypass alone did not do it: a lag begins at the first value it reads, and
  the two commands usually reach the same block. A chain made together with the
  track it is on has no fade, or every render would begin with one.
- **A chain keeps what its effects are given on one bus**, in place of one an
  effect: each is done with it before the next writes it. The copy replaces what
  the bus held, which the delay compensation reads as another signal. An effect
  whose view draws what it is given, an equalizer's, has its own, since a view
  reads the bus once the block is over.

## An input is heard through its track (2027-01-01)

A monitored input went straight to the device at its track's level and pan,
because a stop freezes the tracks: it was heard with none of its effects and
its sends, and sounded otherwise once recorded. It now goes in where the track's
regions do, ahead of its effects.

- **The transport is kept open while one is heard** (`Cmd::TransportOpen`). Open,
  a stop freezes nothing, what leaves the mix stays at full level, and the
  stop's ramp is applied by what reads the takes. A second copy of the track's
  chain that ran apart was the other way, and would have been another plugin
  with another state. It is a command of the engine and not of the protocol,
  since a program that wants the same leaves the group ungoverned.
- **While it is heard, a stopped multitrack works as a playing one does.** Only
  the readers have nothing to read. It is what hearing the sends and the buses
  takes, and it ends when nothing is heard.
- **The effects start empty when it opens and when it shuts** with the transport
  stopped: a tail cut by a stop is of the pass, and one of the input is not of
  the next pass. A pause in which an input is heard loses the tail it kept.
- **What is played by is not made late by another track's effect**, which was
  why inputs went round the mix. The planner is told which node brings it
  (`AnalyzedNode::live`), and what that carries is put in the mix as it comes
  while everything else stays aligned. Recording programs suspend the
  compensation of a track armed or monitored in the same way. What such a track
  holds would be early by as much, so a track that holds something is let out
  only while it is armed.
- **A bus nobody writes joins no path to another** for the planner. The input and
  the file being recorded read one bus of the device, and the file's writer,
  which is in no order, left the whole mix without compensation.
