---
name: clausters-python
description: How to use the Clausters Python client idiomatically — the client/server split and the NRT/RT/embed seam, building both def families as peers (UGen-graph SynthDefs; FaustDefs from the signal API, the box API or Faust source), sending defs asynchronously with the /server_sync barrier, and sequencing with BOTH event patterns and generator routines (and the rule that a routine must never block the clock thread). Consult when writing any client-side Clausters Python.
---

# Clausters Python client

The high-level client (`clients/python/clausters`), a selective port of
SuperCollider's sc3. It carries both def families as peers — UGen-graph
SynthDefs and FaustDefs (the latter from `signals`, from `boxes` or from Faust
source, all equal) — and never treats one as the fallback of the other. It builds OSC and drives a Clausters server — live over
UDP/TCP, offline as an NRT score, or in-process via the embed library — from one
codebase. Code, comments and identifiers are English (project rule); this skill
is the idiomatic map, to be refined over time.

## Mental model

- **Server / client split.** Timing and graph building are *server-agnostic*;
  only `Server` knows how to talk to a server. Keep that line: a `TempoClock`
  never sends; the `Server` sends, reading the running routine's logical time.
- **The seam.** `Server` owns a *communication interface*. Swap the interface to
  retarget the *same* code:
  - live RT → `Server()` (UDP) / `OscTcpInterface` / `Server(latency=...)`,
  - offline NRT → `Server(interface=OscNrtInterface())` (accumulates a score),
  - embedded → the `transport` layer (`Clausters`, `render`) over the cdylib.
- **Three actors:** `Server` (comms + resource allocators), `TempoClock` (tells
  time, schedules), `Routine`/patterns (sequence logic). `Session` bundles a
  `Server`+`TempoClock` with `nrt()`/`live()` factories when you want ergonomics
  without globals.

## Building instrument defs

Two def kinds, both built with **lowercase callables** that compose via Python
operators and become a JSON tree:

```python
from clausters.defs import signals as sig, FaustDef, SynthDef
# Faust signal API -> {"signals":[...]} tree (one node per output):
freq = sig.hslider("freq", 330.0, 20.0, 20000.0, 0.01)
phasor = sig.rec(lambda s: (s + freq / 48000.0) % 1.0)   # explicit 1-sample feedback
fdef = FaustDef.from_signals("sine", sig.sin(phasor * 6.2831853) * 0.2, ...)  # >1 arg = >1 output
```

- `signals`: arithmetic + `sin/cos/...`, `delay`/`delay1` (Faust `'`), `rec`/`self_`
  (Faust `~`, one feedback sample), `hslider`/`nentry`/... (labels become control
  names), `input(n)`, tables. DSP can be built purely from these primitives (e.g.
  a biquad = `rec` + `delay1` per `fi.tf2`).
- **Sample rate:** use `signals.sr()` (the port of Faust's `ma.SR`) — *do not* bake
  an `SR` constant into the graph. `sr()` is a foreign constant (`fconst`) the
  server resolves at def-compile time, so the def stays in tune at whatever rate
  the engine/NRT renderer runs (`freq / sig.sr()`, RBJ coeffs, etc.). `signals.PI`/
  `signals.TAU` are *literals* (Faust's `ma.PI` is one too), so they are plain
  Python floats — no server round-trip.
- `boxes` (imported as `box`): the **Box API**, the peer of `signals` — Faust's
  point-free algebra (`seq`/`par`/`split`/`merge`/`rec`), plus `box.faust(expr,
  *eval_args)`, which compiles any Faust expression (the stdlib included:
  `os.`, `fi.`, `re.`, `pm.`) into a composable `Box`. Each `box.wire()` is a
  *distinct* input (never reuse one). It is a complete def-building API, not a
  helper for `signals`.
- `FaustDef.from_signals/from_box/from_source` — three equal ways to write a
  Faust def: one output at a time, composed processors, or the language itself.
  `SynthDef` (`/def_send synth`) is the **peer family**, not a lesser one: instance-based
  UGen graphs with the full unary/binary maths (the generic op UGens), and the
  only way to reach bus I/O, buffer playback, `send_reply`/`poll` and the FFT
  chain. Combine them freely (a FaustDef voice routed by a SynthDef).
- `/def_send faust` needs a server built with the **`faust` feature** and `/def_send synth`
  the **`synth`** feature — **both are on by default**; only a custom
  `--no-default-features` build can lack one (the server then replies `/fail`).
- Reserved controls `in`/`out` (bus selectors) are added by the server.

## Sending defs is asynchronous — use the /server_sync barrier

`/def_send faust` JIT-compiles on the server's network thread (and `/buffer_*` run on an NRT
thread). The client mirrors scsynth:

```python
fdef.send(srv)                   # RT: BLOCKS until /done (or raises CommandError/ReplyTimeout)
fdef.send(srv, wait=False)       # fire-and-forget (does not block)
srv.sync()                       # barrier: /server_sync->/server_sync.reply, waits for ALL earlier async work
sdef.send(srv, wait=...)         # same shape for UGen defs
```

- `wait=True` (default) blocks on `/done`; `wait=False` only sends — then call
  `sync()` before the `/synth_new` that needs the def.
- In **NRT** `add_*` always *scores* the def at time 0 (the renderer compiles
  before time advances); `wait` does not apply.
- `Server.sync()` is the real barrier (not a `/server_status` round-trip): a `/server_sync.reply`
  guarantees prior compiles/buffer jobs are installed.

## Sequencing: event patterns AND generator routines

Two idioms — pick by the shape of the logic, not by habit.

**Event patterns** — for streams of notes. A `pbind` zips value patterns into
`Event`s; each event plays itself (`/synth_new` with controls, then a scheduled
`/node_free`), so you never hand-write a bundle:

```python
from clausters.seq import pbind, pseq, pwhite
pat = pbind(instrument="rlpf", freq=110.0, cutoff=pseq([400,900,1600]),  # finite -> ends
            amp=pwhite(0.08, 0.18), dur=0.25, legato=1.0)
pat.play(clock, server)                # EventStreamPlayer: a Routine yielding event.delta()
# or: Session.nrt(tempo=2).play(pat)
```

**Generator routines** — for anything beyond a flat note stream: branching,
state, coordinating several nodes, mid-note `/node_set` modulation, conditional
timing. A routine is a generator; `yield <beats>` cedes time to the clock, which
resumes it at that exact logical beat. You can still create `Event`s and call
`event.play(server)` inside it to avoid writing bundles by hand:

```python
from clausters.base import Routine, TempoClock
from clausters.seq import Event

def voice(server):
    for hz in (400, 900, 1600, 900, 400):
        Event(instrument="rlpf", freq=110.0, cutoff=float(hz),
              dur=0.25, legato=1.0).play(server)   # Event emits /synth_new (+ scheduled /node_free)
        yield 0.25                                 # advance the clock; never time.sleep
    # ...arbitrary logic, conditionals, nested routines, etc.

clock = TempoClock(tempo=1.0)
clock.play(Routine(lambda: voice(server)))         # lambda = a 0-arg factory (so reset can re-create it)
```

`server.send_bundle((addr, *args), delay_beats=...)` is the lower level when no
`Event` fits; it stamps each message for its beat (OSC timetag live, score time
in NRT) using the running routine's logical time.

### The golden rule: a routine must NEVER block the clock thread

A routine runs *on the clock thread* (RT) or inside the render loop (NRT).
Blocking it freezes the whole timeline. So inside a routine generator:

- **never** `time.sleep` — `yield` the beats instead;
- **never** call a blocking `sync()` or a `wait=True` def send (they wait on a
  reply). To create a def from a routine, send it `wait=False` and `yield`
  enough time before the dependent `/synth_new` (a non-blocking, yield-able barrier
  is future `OSCFunc`/notification work).

## Timing

`TempoClock(tempo)` — `tempo` is **beats per second**. `beats2secs`/`secs2beats`
convert. Driving:

- NRT: `clock.render()` drains the queue in beat order with no sleeping, then
  `server.render(sample_rate=..., channels=...)` -> `(samples, frames)`.
- RT: `clock.run(seconds)` (start thread, sleep, stop) or `start()`/`stop()`.
- Live `Server(latency=0.2)` (scsynth `s.latency`): places timetags slightly
  ahead so bundles arrive on time — without it the server logs `late bundle ...
  executing immediately`. Size `clock.run(...)` as
  `beats2secs(total_beats) + latency + tail`.

## Resources, control, errors

- The id pools live on `Server`: `nodes`, `audio_buses`, `control_buses`,
  `buffers`. Everything addressed to a resource is that resource's own method,
  and `server=` defaults to the ambient one:
  `Synth(name, {ctl: val}, target=0, server=srv)`, `node.set({...})`,
  `node.map(ctl, bus, audio=False)`, `node.free()`,
  `Group(server=srv)` / `Group.graph(name, ports, server=srv)`,
  `Bus.control(server=srv)` and `bus.set(v)` / `bus.get()` / `bus.watch()`,
  `Buffer.alloc(frames, channels, server=srv)` and `buf.gen(...)` /
  `buf.query()` / `buf.get_samples()` / `buf.free()`.
- Errors: `clausters.errors` hierarchy (all subclass `ClaustersError` *and* the
  matching builtin). Notably `LibraryFeatureError` = the cdylib was built
  without a feature; `CommandError` = a `/fail` reply; `ReplyTimeout`.

## Build & run

- Live server (Faust is a default feature): `cargo run --release`.
- NRT render / embed needs the cdylib **with features**:
  `cargo build --release --features embed,realtime,faust`. A plain `cargo build`
  overwrites `libclausters.so` without the FFI symbols → `LibraryFeatureError`
  (rebuild with the features).
- A server and its client run in **one** Bash invocation (`AGENTS.md`, "E2E
  testing rule"); a manual test through the launcher first checks which
  binaries it resolves ("Testing through the launcher", below).

## Testing through the launcher

`Session.gui()`, the `clausters` console script and the FFI loaders resolve
their native artifacts with precedence **env override → bundled copy inside
the package (`clients/python/clausters/_bin/`, `_libs/`) → workspace
`target/`**, and the bundled copy goes stale the moment a crate is rebuilt
(`AGENTS.md` states the rule). Before a manual or visual test:

1. **Check how the client is installed.** `scripts/install-venv.sh` makes a
   full install by default (a copy in site-packages, with binaries of its
   own) and `--editable` an editable one; `.venv/bin/python -c "import
   clausters; print(clausters.__file__)"` says which. A copy is refreshed
   whole with `scripts/install-venv.sh --refresh`, or switched to editable
   with `--editable`.
2. **With an editable client, refresh the bundled copy**:
   `scripts/refresh-bin.sh` (wraps `clients/python/build_native.py`: rebuilds
   server + FFI + GUI host in release and stages everything into
   `_bin`/`_libs`; `scripts/refresh-bin.sh shell` also runs that example with
   the `.venv` Python, `--skip` skips the rebuild).
3. **Or point the overrides at the workspace build** (`CLAUSTERS_GUI_BIN`,
   `CLAUSTERS_BIN`, `CLAUSTERS_LIB`, `CLAUSTERS_FFI_LIB`), which is what a
   check by script does with one debug binary ([[clausters-gui]], "Checking
   what the host does, with nobody at the screen").

## Closing a feature

Closing is `AGENTS.md`'s "Closing a milestone", and its language rules are
`AGENTS.md`'s "Language conventions" (the API's own verbs among them). What is
the client's: the docstrings are the Python book's source, so a feature's user
reference is written there; the port to the web client is in the same change
or named in `clients/web/PLAN.md` ("The packages move together"); after a
signature change, `npx pyright` in `clients/python`. Verbs from other domains
keep their own APIs' words (`subprocess.terminate()`, shell `kill`).
