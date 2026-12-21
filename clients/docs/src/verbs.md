# The ambient verbs: play, plot, scope, render

Four free-standing functions cover the interactive loop: **`play`** sounds a
thing now, **`plot`** shows a thing, **`scope`** watches what is sounding,
**`render`** turns a thing into audio. Each is one verb for many kinds — hand
it whatever you have, and it resolves the **ambient context** (the running
session, else the default session) so a quick take never spells out a server,
a clock or a GUI host:

```python
from clausters import Server, play, plot, render
from clausters.defs import sine

Server().boot()
node = play(sine(440.0) * 0.2)       # a bare expression, sounding now
node.free()                             # ...and gone
plot(sine(440.0) * 0.2, dur=0.02)    # the same signal, on screen
stats = render(sine(440.0) * 0.2, dur=2.0, path="beep.wav")
```

```ts
import { Server, play, plot, render } from "clausters";
import { sine } from "clausters/defs";

await new Server().boot();
const node = await play(sine(440.0).mul(0.2)); // a bare expression, sounding now
node.free();                                   // ...and gone
await plot(sine(440.0).mul(0.2), { dur: 0.02 });   // the same signal, on screen
const stats = await render(sine(440.0).mul(0.2), { dur: 2.0, path: "beep.wav" });
```

The verbs carry one semantic each, and the split is deliberate:

- **`play`** is for what already sounds directly — it starts something *now*
  (or on the clock's next beat) and returns a handle to it.
- **`render`** is the **change of state**: it evaluates a *generator* thing (a
  def, a pattern, a form element — an algorithm that describes sound) into a
  *generated* one (samples — random-access audio). Offline by default, into
  memory or a file; either way it reports what it did.
- **`plot`** is the visual sibling of `render`: the same render, drawn
  in its own window instead of returned.
- **`scope`** is the *live* one: where `plot` draws a thing that was rendered
  once, `scope` opens a window that follows a running server's audio buses
  frame by frame, with no per-frame messages from the script.

Each playable kind also carries the same ambient `.play()` method; the free
function is the uniform entry that picks the right one.<!-- web --> `play` is
synchronous; `plot`, `scope` and `render` resolve with a promise, because
opening a host and running a render both wait and a page may not block.<!-- /web -->

## What each verb accepts

**Playables** — `play(x)`:

| You hand it | It does | Returns |
|---|---|---|
| an `Event`, or a plain {{alt **dict** || **object**}} of event keys | one note, now (timetagged at the logical beat inside a routine) | the **completed event** — the derived keys (`freq`, `sustain`, …) plus `node`/`server` written in; `.free()` cuts it, `.release()` ends it musically (gate 0 when it releases by gate) |
| an event pattern (`EventPattern`: a `pbind`, or a `pseq`/`prand`/`pn` over event patterns only) | schedules it on a clock | the `EventStreamPlayer` — `.stop()` |
| a `Routine` / `Stream`, or a bare **generator** | schedules it on a clock | the routine |
| a **bare expression** — a `Ugen` graph, a `ChannelList` of them, a Faust `Signal` or `Box` | wraps it in an ephemeral def (adding the `out` if it lacks one; a channel list lands on buses 0, 1, …), sends and instances it once the server has it; it sounds until you free it | the `Synth`{{alt  || , through a promise}} — `.free()` |
| a def — `SynthDef` / `FaustDef` / `GraphDef` | sends and instances it once the server has it, with optional `controls` | the `Synth` (or instance `Group`){{alt  || , through a promise}} — `.free()` |
| an `Automation` | plays it as a **channel's curve**: it sets its control on the notes of its channel, on the clock it is played on | the curve — `.stop()` |
| a `Timeline` | plays it on its own clock, on the ambient server | the timeline — `.stop()` (and `pause`/`locate`/`loop`) |
| an `EventSequence` | loads it as an event lane on a transport of its own, its pass ending where its contents do; boots a server for the default session when there is none | the `Transport` it plays on{{alt  || , through a promise}} — `.stop()`, `.wait()` (and `pause`/`locate`/`loop`), in the sequence's beats, and `.free()` to give the transport back |
| a `Buffer` | sounds it through the stock playbuf instrument (`rate`/`amp` controls, freed when the take ends) | the `Synth`{{alt  || , through a promise}} — `.free()` cuts the take early |
| anything with `play(destination)` (the timeline-item protocol: `OscItem`, `MidiItem`, …) | dispatches to it | whatever it returns |

A **value pattern** (`pseq([1, 2, 3])`, `pwhite`, …) is not a playable: a
`Pattern` is the definition of a generator, and what plays is a pattern whose
values are events. `play` refuses one by name; `render` generates its values.

Everything `play` returns knows how to **end what it started** — even the
self-terminating kinds, whose duration can be extreme: a note frees itself
after its sustain, but the completed event's `.free()` cuts it *now*; a take
ends on its own, but the handle's `.free()` interrupts it. (The release already
scheduled at play time still arrives; it lands on a node that is gone and is
harmless.)

### An event carries its curves

An `Event` takes `automation`: a list of `Automation`, each over one control of
the note — {{alt `{"control": "cutoff"}` || `{ control: "cutoff" }`}}, or {{alt `{"bend": True}` || `{ bend: true }`}} for its pitch, in
semitones — with its points in beats from the note's start. Whatever plays the
event plays them, so a pattern, a routine and a timeline all do, and
`{{api render_events}}` keeps them as the notes' own curves:

```python
from clausters import Event, play
from clausters.document import Automation

play(Event(degree=0, dur=2.0, legato=1.0, automation=[
    Automation({"control": "amp"}, [(0.0, 0.0), (1.0, 0.3), (2.0, 0.0)]),
    Automation({"bend": True}, [(0.0, 0.0), (2.0, 2.0)]),
]))
```

```ts
import { Event, play } from "clausters";
import { Automation } from "clausters/document";

play(new Event({ degree: 0, dur: 2.0, legato: 1.0, automation: [
    new Automation({ target: { control: "amp" }, points: [[0.0, 0.0], [1.0, 0.3], [2.0, 0.0]] }),
    new Automation({ target: { bend: true }, points: [[0.0, 0.0], [2.0, 2.0]] }),
] }));
```

A **channel's** curve is a playable of its own:
{{alt `play(Automation({"control": "amp", "channel": 0}, points))` || `play(new Automation({ target: { control: "amp", channel: 0 }, points }))`}} sets that control
on every note of the channel (an event's `channel` key, counted from 0; a
target with no `channel` reaches every one), sounding and to come. It holds its
last value past its end, and `.stop()` ends it. A note's own curve over the
same control wins, and a bend adds to the note's own.

**Nothing is built on the server for either.** The note is the plain synth it
always was, and the client sets the controls its curves drive, one value every
block, in timed bundles a little ahead of the clock; a control with no curve is
the plain value it always was. Three things follow from that:

- a curve reaches a note **from its start to its off**, and the note keeps the
  last value through its release. The off is the last instant the client knows
  the node is there, and a `/node_set` to a node that is gone fails an offline
  render;
- a channel's curve reaches the notes played on **the clock it is played on** —
  outside a routine, the default one, which is the clock a pattern plays on;
- in real time the values arrive on time only while the client stays ahead of
  its clock: a {{alt process || tab}} stalled for longer than its lead sends them late.
  Offline they are exact.

A curve in an `EventSequence` is read by the server instead, on the transport's
own position (see [Event sequences](timelines.md#event-sequences-events-as-data)),
and one inside a def (`{{api env_gen}}`) by the node itself.

**Plottables** — {{alt `plot(x)` || `await plot(x)`}} (each call opens its own window; see the
{{alt [`plot` API](api/clausters.plot.md) || [API reference](api/index.md)}} for the display options — `view: "spectrum"`, rulers,
ranges):

| You hand it | What you see |
|---|---|
| a def, or a bare expression (`Ugen` / `Signal` / `Box`) | its output, rendered offline for `dur` seconds — one lane per channel |
| an `Env` | the curve as the engine's own `EnvGen` plays it (gate-released at its sustain point) |
| a `Bpf` | the same curve in absolute coordinates, evaluated the same way, labelled with the curve's own name |
| a `Buffer` (or buffer number) | its contents, fetched from the live server |
| any iterable of numbers — a {{alt list || array, a `Float32Array`}}, a value pattern (`pseq`, `pwhite`, …), a stream | the sequence, index on the x axis (endless ones cap at `n`) |
| an `EventSequence` or a `Timeline` | its notes on a roll nobody edits; with {{alt `view="score"` || `{ view: "score" }`}}, the page they are read into, in the continuous layout, which nobody edits either |
| a symbolic score (`Score`) | its page, in the continuous layout, which nobody edits |

A signal is drawn in the audio editor's view: the wheel zooms and pans its time
axis, the rulers follow, and the pointer reads out the sample under it. Audio
(a def, an expression, a buffer) stands on full scale, and what leaves it is
marked; an envelope, a curve or a sequence of numbers stands on a value
axis fitted to it, with no marks past full scale and no curve drawn between its
values, since neither means anything for values. Notes open in the notes and
score editors, through `edit`, and {{alt `plot` returns || `plot` resolves with}}
the editor.

**Scope views** — {{alt `scope(bus, view=...)` || `await scope(bus, { view })`}}, one window each:

| `view` | It shows |
|---|---|
| `"signal"` (default) | a triggered **oscilloscope** over `channels` adjacent buses — every frame aligned on a rising crossing of `trigger` in the first channel, so a periodic signal stands still and the channels keep their true relative phase |
| `"phase"` | a **goniometer** of the pair `bus` / `bus + 1`: mono draws a vertical line, anti-phase horizontal, with the correlation under the field |
| `"spectrum"` | a live **FFT** curve per channel, hertz on `{{api freq_scale}}` against dB over `[{{api db_floor}}, {{api db_ceil}}]` |

{{alt `win.set(...)` || `win.set({...})`}} retunes any prop of the open view while it runs, and `win.close()` closes the window — after which the host stops recording whatever no open view is drawing any more. Naming a bus is all a script does: the host asks the server to record it.

**Renderables** — every offline path but a value pattern's returns a
`RenderStats` (see [What a render gives back](#what-a-render-gives-back)):

| You hand it | It does |
|---|---|
| a binary **score** ({{alt `bytes` || `Uint8Array`}}) | the embedded offline renderer, unchanged |
| a def, or a bare expression | instances it offline for `dur` seconds — the audible sibling of `plot(def)` |
| a `FormElement` | with a `destination`, delegates to the element's own render (RT or NRT by the destination); without one, **bounces** it in an ephemeral offline session |
| a `Timeline` | the same dual path |
| an event pattern, a `Routine`/`Stream`, a generator | offline bounce only — they are forward-only; sounding them live is `play`'s job |
| a value pattern (`pseq`, `pwhite`, …) | the values it generates, as a {{alt list || array}} (an endless one needs `count`) |

**The tempo is the clock's.** Neither verb takes one: `play` and `render` both
take an optional `clock`, and use a default one when none is given. A render
bounces in an **offline session** — the one its `clock` belongs to, which has to
be a clock of `Session.nrt()` (on its `LogicalTimebase`), or, with no `clock`, a
session of the render's own at tempo 1.0:

```python
offline = Session.nrt()
offline.clock.set_tempo(2.0)                      # two beats a second
render(pbind(degree=pseq([0, 2, 4]), dur=1.0), clock=offline.clock)
```

```ts
const offline = await Session.nrt();
offline.clock.setTempo(2.0);                      // two beats a second
await render(pbind({ degree: pseq([0, 2, 4]), dur: 1.0 }), { clock: offline.clock });
```

Every offline path with no `clock` starts from an **empty** session of its
own, so whatever the take names has to ride along in `defs`.

## How it works

Each verb separates **coercion** from **dispatch**. `play` first coerces the
language-level things (a {{alt dict || plain object}} into an `Event`, a generator into a `Routine`, a
bare expression into an ephemeral def via {{alt `clausters.defs.as_def` || `asDef`}}), then
dispatches on the `.play()` the kinds already carry. `plot` and `render` share
the same expression coercion and the same def-to-samples change of state, so
`plot(x)` shows exactly what `render(x)` returns and `play(x)` sounds.

They part company on one word. `play` and `plot` are **conveniences** — free to
infer what you meant, so `plot` sizes its render from the expression and a
stereo pair shows two lanes without being told. `render` is part of the **NRT
interface**: its `channels` is how many outputs the offline server *has*, a
fact about the render and not about the graph, so it derives nothing. An
expression wider than that would write its surplus onto internal buses that
reach no file, so it {{alt raises || throws}} and names the fix ({{alt `render(dup(sig, 4), channels=4)` || `render(dup(sig, 4), { channels: 4 })`}}) instead of quietly returning half the take.

Ambient resolution is uniform: {{alt `server=None` || no `server`}} takes the running session's
server, else the booted default ({{alt `Server().boot()` || `await new Server().boot()`}}); {{alt `clock=None` || no `clock`}} takes the
running routine's clock or, outside one, the default session's, created and
started on first use. Passing {{alt `server=` / `clock=` || `server` / `clock`}} explicitly overrides
per call — see [Sessions](sessions.md) for how sessions scope this.

## Rendered, not played: a form element

A `FormElement` is **not** playable, on purpose. The verbs follow the
generated/generator split `form` is built on: an element still needs
its change of state (the flatten/bounce), so its door is `render` —
`play(element)` {{alt raises a `TypeError` || throws a `TypeError`}} that points there. A flat `Timeline`,
being already generated, *is* playable. The full story is in
[The document](document.md); the design record lives in the server book.

## The offline session

Under `render` sits a {{alt third || third `Server`}} carrier, beside the live ones: one that **writes time instead of waiting for it**.

```python
session = Session.nrt()
session.clock.set_tempo(2.0)
instrument.send(session.server)
session.play(pbind(degree=pseq([0, 2, 4]), dur=0.5))
stats = session.render(channels=2)
```

```ts
const session = await Session.nrt();
session.clock.setTempo(2.0);
await instrument.send(session.server);
session.play(pbind({ degree: pseq([0, 2, 4]), dur: 0.5 }));
const stats = await session.render({ channels: 2 });
```

`Session.nrt()` gives a `Server` whose {{alt interface || connection}} accumulates every command as a timestamped **score** instead of sending it; `session.render()` drains the clock — logically, with no sleeping — and hands that score to the engine's own renderer, running as fast as the machine manages.<!-- python --> No audio device, no socket and no server process: the renderer is the `clausters` binary the package bundles.<!-- /python --><!-- web --> No `AudioContext`, no gesture, no socket and no server process: the renderer is the same wasm that makes the page's sound.<!-- /web -->

Nothing above the carrier changes: the same patterns, defs and routines play into it, because only the connection under the `Server` is different. That is what makes a session written for a live take renderable without editing a line of it — and the score it writes is **byte-identical** in both clients for the same session, which the web package asserts against vectors the Python client writes.

## Caveats

- **An endless source needs `until`.** {{alt `render(pbind(...))` || `render(pbind({...}))`}} with an infinite
  pattern would never drain; pass {{alt `until=beats` || `{ until: beats }`}} to bounce a fixed length. With
  none, an event pattern is refused after a million events rather than rendered
  forever, and a value pattern is bounded the same way by `count`.
- **A take ends on its last event, unless you give it a `tail`.** The last
  event of a bounced pattern is the gate closing on its final note, so a take
  that stops there cuts the release and ends on a click. {{alt `tail=0.5` || `{ tail: 0.5 }`}} goes on
  half a second past it. There is no default length, because how long is only
  yours to know — what the last event set going, a release, an echo. The same
  `tail` is on `session.render`, which renders a session's score the same way;
  a def's length is its `dur`, and a binary score still ends on its own last
  bundle.
- **`play(def)` waits for the server to have the def** (the `/done` of the
  def send) before it instances it, since a Faust def compiles on a thread of
  its own and a node made before that names a def the server does not have
  yet. {{alt It blocks || It answers a promise of the node}}; offline,
  nothing answers and the score is ordered, so the def and its node go in at
  once. Inside a routine on a live server, send the def before the routine
  starts ({{alt `d.send(server)` || `await d.send(server)`}}) and instance it
  with `Synth`, since a routine never waits on the server.
- **`play(buffer)` needs the buffer's length.** On a live server it queries an
  unfilled handle; offline (NRT) the handle must carry `frames` up front.
- **Beats read as seconds outside a clock.** An interactive `play(event)` (no
  routine in flight) times itself on wall time at tempo 1.0, exactly like a
  bare {{alt `Event().play()` || `new Event().play()`}}.

## What a render gives back

Every render — the free-standing `render`, `Session.render`, `Server.render` —
returns one `RenderStats`. There is a single return type whatever you ask for,
because **`path` chooses where the audio goes, not whether there is a result**:

| field | what it is |
|---|---|
| `frames` | length in frames (one frame = one sample per channel) |
| `channels` | how many channels were rendered |
| `{{api sample_rate}}` | the rate it was rendered at, in Hz |
| `duration` | `frames / {{api sample_rate}}`, in seconds |
| `events` | how many score events the render executed |
| `peak` | peak magnitude **per channel**, in channel order |
| `rms` | RMS **per channel**, over the whole render |
| `seed` | the seed its stochastic UGens started from — pass it back to replay this take |
| `path` | the file it was written to, or {{alt `None` || `null`}} |
| `samples` | the audio, interleaved {{alt `float32` || `Float32Array`}} — or {{alt `None` || `null`}} when it went to a file |

`peak` and `rms` are measured by the renderer *as it streams*, not by a pass
over the result afterwards, so they cost nothing extra and exist even when the
samples never came back; they are measured by the shared core, so they are the
same numbers the server and the other client report for the same audio:

```python
stats = session.render(sample_rate=48_000.0, channels=2)
print(f"{stats.frames} frames ({stats.duration:.2f} s), peak {max(stats.peak):.3f}")
if max(stats.peak) > 1.0:
    print("it clips")
```

```ts
const stats = await session.render({ sampleRate: 48_000, channels: 2 });
console.log(`${stats.frames} frames (${stats.duration.toFixed(2)} s), peak ${Math.max(...stats.peak).toFixed(3)}`);
if (Math.max(...stats.peak) > 1.0) {
    console.log("it clips");
}
```

### Where the file is written

<!-- python -->
`path` does not hand the samples to Python to be written out. The score goes to
the **server's own offline renderer** (`clausters --nrt`), which streams
straight to disk:
<!-- /python -->
<!-- web -->
With a `path` the take is written to that file, and the file is where every
path this client takes is: the page's own storage — the origin private file
system — in a tab, and the disk under node. It is also what `Buffer.read` and
the engine's `/buffer_allocRead` read in a tab, so a take written by a render
loads straight into a buffer:
<!-- /web -->

```python
stats = session.render(sample_rate=48_000.0, channels=2, path="take.wav")
stats.samples          # None - the audio is in take.wav
stats.path             # 'take.wav'
```

```ts
const stats = await session.render({ sampleRate: 48_000, channels: 2, path: "take.wav" });
stats.samples;         // null - the audio is in take.wav
stats.path;            // "take.wav"
```

<!-- python -->
Two things follow. First, a long bounce never lands in the client: a
sixty-second stereo render is 5.7 million floats, and not carrying them across
is most of the reason the file path is several times faster than the in-memory
one. Second, the file's format is the server's to choose — `sample_format` is
`"float"` (the default), `"double"`, `"int32"`, `"int24"`, `"int16"` or
`"int8"`.
<!-- /python -->
<!-- web -->
The file's format is the server crate's: `sampleFormat` is `"float"` (the
default), `"double"`, `"int32"`, `"int24"`, `"int16"` or `"int8"`, and the framing and the conversion are the
ones a native render writes. What a page cannot do is stream while rendering:
its renderer is the wasm engine in the tab, so the samples exist in full before
the file is written.
<!-- /web -->
**Float32 is the default everywhere**, because f32 is what the engine computes
in and what buffers hold, so writing and reading one loses nothing.<!-- python -->

Because the renderer is the `clausters` binary, `path=` needs that binary
findable — the same lookup `clausters.launch` uses (the wheel bundles it).<!-- /python -->

This holds for **every** kind of render, a bare expression included:

```python
render(sine(440.0) * 0.2, dur=2.0, path="beep.wav").samples   # None, like the rest
```

```ts
(await render(sine(440.0).mul(0.2), { dur: 2.0, path: "beep.wav" })).samples;   // null, like the rest
```

A render that sends its audio to a file writes it in the server's renderer; the
samples a render kept in memory are saved with `SoundFile.write` below. Either
file is read back by the same decoder, whichever wrote it.

### Sound files: `SoundFile`

`SoundFile` stores an audio file's path and metadata: frame count, channel
count, sample rate, codec and sample format. `open` reads this metadata,
`read` decodes samples into an interleaved {{alt `array('f')` || `Float32Array`}}, and `write` saves
samples as WAV:

```python
from clausters import SoundFile
from clausters.defs import Buffer

take = SoundFile.open("take.wav")
take.frames, take.channels, take.sample_rate, take.codec   # the header
samples = take.read()                  # interleaved float32, decoded now
head = take.read(0, 4800)              # the first 4800 frames

stats = render(sine(440.0) * 0.2, dur=2.0)
SoundFile.write("beep.wav", stats.samples, stats.channels, stats.sample_rate)

buf = take.to_buffer()                 # the same command as Buffer.read(take)
copy = buf.write("copy.wav")           # returns a SoundFile for the saved file
```

```ts
import { SoundFile } from "clausters";
import { Buffer } from "clausters/defs";

const take = await SoundFile.open("take.wav");
take.frames; take.channels; take.sampleRate; take.codec;   // the header
const samples = await take.read();     // interleaved float32, decoded now
const head = await take.read(0, 4800); // the first 4800 frames

const stats = await render(sine(440.0).mul(0.2), { dur: 2.0 });
await SoundFile.write("beep.wav", stats.samples!, stats.channels, stats.sampleRate);

const buf = await take.toBuffer();     // the same command as Buffer.read(take)
const copy = await buf.write("copy.wav");   // returns a SoundFile for the saved file
```

These local file operations use the Clausters native library{{alt  || , compiled to wasm,}} and do not
require a running server. Reading supports WAV, FLAC, OGG/Vorbis, MP3,
MP4/AAC, ALAC and AIFF. Integer audio is scaled to `[-1, 1]`; floating-point
audio can exceed that range. Reading preserves the file's sample rate.
Writing produces WAV with {{alt `sample_format="int16"` || `sampleFormat: "int16"`}}, `"int8"`, `"int24"`, `"int32"`, `"float"` or `"double"`.<!-- web --> Paths name the page's storage in a tab and the disk under node.<!-- /web -->

`{{api to_buffer}}()` loads the file into a new `Buffer` on the selected server.
The server must be able to read the path; for a remote server, a path on the
client's machine may not be accessible there. `Buffer.write(path)` saves a
server buffer and returns a `SoundFile` describing the saved file.

`SoundFile.empty(channels, frames, {{api sample_rate}})` describes silence with
{{alt `path=None` || `path` null}}, without creating a file or allocating samples. Its `read()`
returns zeros and its `{{api to_buffer}}()` allocates a zeroed server buffer. An
audio editor asks for a destination on its first save. `take.source` returns
a document `Source` with the file's path and metadata, or a volatile source
when there is no path.

### Interleaved, and how to split it

Samples are **interleaved** everywhere: `L R L R …`, `frame * channels +
channel`. That is not an arbitrary choice — it is the server's own buffer
layout, the order `/buffer_getRange` indexes and `/buffer_export` writes — so audio *going
to* the server needs no conversion at all.

For analysis on the client side, split it:

```python
from clausters.render import channels, interleave

left, right = channels(stats.samples, stats.channels)
stats.channel(0)                     # the same thing, one channel
back = interleave(left, right)       # the inverse
```

```ts
import { channels, interleave } from "clausters/render";

const [left, right] = channels(stats.samples!, stats.channels);
stats.channel(0);                    // the same thing, one channel
const back = interleave(left, right); // the inverse
```

Both directions are strided copies — deinterleaving a
sixty-second stereo render takes milliseconds, a few percent of the render
itself — so there is no reason to keep per-channel copies around. Reach for
`channels` when you are measuring or plotting one channel, and leave the
interleaved buffer alone the rest of the time.

### Every render is a new take, and you can ask for an old one

A score with a random process in it — `{{api white_noise}}`, `dust`, an `{{api lf_noise1}}`
sweeping a filter — renders **differently every time**:

```python
a = session.render(channels=2)
b = session.render(channels=2)
a.samples == b.samples      # False: two performances of the same take
```

```ts
const a = await session.render({ channels: 2 });
const b = await session.render({ channels: 2 });
a.samples!.every((x, i) => x === b.samples![i]);   // false: two performances of the same take
```

That is the point of writing a random process into a take. Playing it again is
another performance, and a renderer that quietly gave you the same one would be
hiding the thing you asked for.<!-- web --> (The engine's own entropy source does
not exist on wasm, so the client draws the seed from the platform's `crypto`
and forwards it — without that, every take of a noisy score in a browser would
be the same take.)<!-- /web -->

Reproducibility is the *request*, and `stats.seed` is what makes it possible to
make. Every render reports the seed it started from, whether you chose it or it
drew one:

```python
take = session.render(channels=2)
print(take.seed)                            # 12157665459056928801

again = session.render(channels=2, seed=take.seed)
again.samples == take.samples               # True, sample for sample
```

```ts
const take = await session.render({ channels: 2 });
console.log(take.seed);                     // 12157665459056928801n

const again = await session.render({ channels: 2, seed: take.seed });
again.samples!.every((x, i) => x === take.samples![i]);   // true, sample for sample
```

So the working habit is: render until you like what you hear, write down
`stats.seed`, and from then on that take is a value you can pass around — into a
golden file, into a bounce, into a take that has to sound the same tomorrow.
The seed sequence belongs to the render, so a fixed seed reproduces in any
process, at any worker count, in memory or through a file.

This is the same rule the client's own random context has always followed: a
`pwhite` draws unpredictably until `main.seed(n)` or `session.seed(n)` pins it
(see [Routines and clocks](routines-and-clocks.md)). The two seeds are
independent — one is the server's noise UGens, the other is the client's
patterns — but they answer to the same idea, so a take that has to repeat
exactly pins both.

{{alt `examples/buffers/render_then_load.py` || `examples/buffers/render-then-load.html`}} runs the whole loop — render to a file, read it back, load it into a buffer and play it.
