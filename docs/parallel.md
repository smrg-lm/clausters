# Parallel groups (`/group_parallel` and `--workers`)

A graph that no longer fits in one core can run its independent parts on several: Clausters can process the children of a marked group in parallel **stages** derived from the same bus analysis that powers the auto-sorted groups ([`auto-order.md`](auto-order.md)). The result is the analogue of supernova's `ParGroup`, except the independence is **inferred and verified** by the engine instead of promised by the user — a wrong declaration cannot corrupt audio, it just serializes.

## Usage

```sh
clausters --workers 3                       # real-time server, 3 DSP threads
clausters --nrt score.osc out.wav --workers 3   # faster offline renders too
```

```text
/group_parallel groupID mode    # 1 = process children in stages, 0 = strict order
```

Both clients spell the command as a verb on the group: `group.parallel()` /
`group.parallel(false)` in Python and TypeScript alike (`Group.auto_order` /
`autoOrder` is its pair — see [`auto-order.md`](auto-order.md), the same
analysis read for the other question).

From the Python client, `workers` is a first-class argument on every path that
owns the engine: `Session.live(workers=3)` / `Server.boot(workers=3)` for a
launched server (`None`, the default, emits no flag so the server's own
config-file `[server].workers` still applies), `Session.embed(workers=3)` for
the in-process server, and `session.render(workers=3)` / `ipc.render(...,
workers=3)` for offline scores.

Without `--workers` (the default) everything stays sequential; `/group_parallel` is then a no-op flag, accepted and remembered. The flag is schedulable in timed bundles and valid in NRT scores, like `/group_sortMode`.

The layout that benefits is *independent chains*: subgroups (voices, mixer channels) under one parallel group, each chain writing its own buses. Each child of the parallel group — synth or whole subgroup — is one unit; units that touch disjoint buses run concurrently.

## How stages are formed

Per processing block the engine scans the group's children **in order**, batching them greedily into a stage while each next unit:

- writes nothing the stage already reads or writes,
- reads nothing the stage writes, and
- draws from no random generator a stage member draws from.

The last rule is the random UGens': they draw from the server's shared generators (`/server_seed` in [`schemas.md`](schemas.md)), and two units drawing from one generator draw in child order or not at all reproducibly. Units meant to run side by side and draw randomness select different generators with `RandID`. A conflicting unit closes the stage and opens the next one, so anything that *must* be ordered (two writers summing into the same bus, a reader after its writer) is automatically serialized — same-bus mixing keeps the child order, exactly like sequential execution. A **dynamic** unit (a bus index computed by a signal: the engine cannot know what it touches) always runs alone. Nested parallel groups dispatched to a worker run sequentially inside it (parallelism does not nest in v1).

**Buses are compared in lanes**: the audio buses in 4096 (so on a server of the default shape each is a lane of its own) and the control buses in 512 of their own, apart from the audio ones, so a meter writing control bus 16 runs beside a chain writing audio bus 16. Past those counts two buses can share a lane, which serializes two units that do not touch each other's buses: parallelism lost, never correctness. So does a node whose buses are in more than six places of the space far from each other, which is taken as one that may touch any.

**A GraphDef can declare its group parallel** (`"parallel": true`, [`schemas.md`](schemas.md)): its instances are made with the mark, since the group an instance is made in has an id its caller never sees.

**What two units sum into one bus serializes them, so a mixer sums at the destination.** A multitrack's tracks' group (`clausters_editing::instance::TRACKS`) is a parallel one: each track writes buses of its own and no other, and what carries it into the master, a group or a shared reverb is a node of that destination, one unit for all that goes into a bus. So the tracks run side by side whatever they share, and each sum is made in one order. Measured on sixty-four tracks, each with an effect of 32 filters a channel: a render 3.5 times faster over four workers, and in real time a callback that one thread takes past its period (111%) brought to 46% of it (`crates/clausters-app-engine/tests/multitrack_playback.rs`, `the_tracks_group_in_parallel_measured`). The applications' engine and their renders run on half the machine's threads, at most four (`clausters_app_engine::workers`), and a program that opens the engine names another count (`--workers` on `clausters-gui` and `clausters-editor`).

**In an auto-sorted group the order is the one with the fewest stages.** A stage ends at the first unit that waits for one in it, so where a unit stands decides what runs together: two groups of tracks with their sums one after the other are four stages, and the tracks, then the sums, are two. `/group_sortMode 1` on a parallel group sorts by how many units stand before each, one waiting for the next, and keeps the order found among those that are level. A group ordered by hand is run in the order it has.

**The instruments run side by side too**: the multitrack's voices' group (`clausters_editing::instance::VOICES`) is a parallel one, each instrument that is one node a unit of it, and the notes of a track's boxes, a synth each, another, in a group of the track's (a lane's note names the group it is made in, [`schemas.md`](schemas.md)).

The masks come from the same per-def analysis as the auto-sorted groups (`In`/`Out`/ `ReplaceOut` and the Faust reserved `in`/`out` buses, constants and controls; `/node_set` on a control used as a bus index re-ships the masks), but the copy the scheduler trusts lives **in the engine**, shipped with each synth — stage safety never depends on network-side state.

## Determinism

Parallel rendering is **bit-identical** to sequential rendering. Stage members touch pairwise disjoint buses, read nothing the stage writes and draw from pairwise different generators, so their results are independent of worker interleaving; stages and the serialized conflicts preserve child order. `crates/clausters-server/tests/parallel.rs` pins this down for live engines and NRT renders, including across an `/node_set` that retargets a bus. Goldens, the RT/NRT sample-identity guarantee and the `--workers` flag therefore compose: workers only change wall-clock time.

## Workers and the real-time path

`--workers N` spawns N DSP threads at startup. The audio thread (the conductor) publishes each stage with a few atomic stores, the workers and the conductor race through it with an atomic work-stealing cursor, and the conductor spin-waits (bounded, no locks) for completion. Idle workers spin briefly, then yield, then park; waking a parked worker costs one `unpark` syscall. The conductor path allocates nothing (`crates/clausters-server/tests/rt_safety.rs` covers it, parallel dispatch included).

**On Linux the workers are real-time threads, as the audio thread is**, and share its reserved cores ([`architecture.md`](architecture.md), "Real-time health"): the audio thread waits for them inside the block, so whatever delays a worker delays the block. Where the promotion is refused the log says so, and late blocks are to be expected while other programs are busy.

**In real time the workers are woken only while the load asks for them.** A worker waiting for a stage spins through everything the conductor does alone, so a graph one core carries pays for the workers in CPU and gets nothing back: measured on sixty-four tracks with no effects, which take 39% of a 1024-frame callback on one thread, four workers forking every stage used 157% of a core for a callback 10% shorter. So the pool forks by the load when a device paces it (`server::workers::Dispatch`): it reckons what each callback would cost on one thread (its blocks' wall time, with each forked stage's replaced by the work every thread did in it), forks once a callback passes 70% of its period, over one worker for each further 70%, and goes back to fewer once the load has stayed under 50% of a thread for half a second. A callback that runs out of its period in its first blocks forks at once, inside it. When the callback is answered and leaves more than 2 ms idle, the workers park at once instead of spinning into it; a shorter idle is spun through, since the next callback would wait for a parked worker to wake. An offline render has no deadline and wants the throughput: it forks every stage over every worker, as before. Either way the samples are the same (see "Determinism" above).

Measured on an i7-12700H's performance cores (`crates/clausters-app-engine/tests/multitrack_playback.rs`, `the_tracks_group_in_parallel_measured`): a light multitrack over four workers costs the CPU of one thread, and sixty-four tracks of 32 filters a channel, 111% of the period on one thread, take 46% over the worker the load asks for, at 135% of a core where forking over four took 179%. A load that changes is the cost of this rule (`a_parallel_group_s_changing_load_measured`): one that jumps from nothing to past the period at once is late for the callback it jumps in, which a pool forking every stage also is when the CPU's clock is low; a load that comes and goes every 100 ms is late once in 2250 callbacks of 64 frames, and once in 563 of 256 frames where forking every stage was late eleven times.

Measure before reaching for it: `cargo run --release --example bench` ends with a `/group_parallel` section (8 chains × 125 sines on disjoint buses) comparing worker counts — on the development machine it peaks around 3× with 3 workers and degrades past the physical core count. A graph that already fits in one core gains nothing; a stage with fewer units than workers caps the speedup at the unit count.

## Not in the browser, and it cannot be

The in-page engine (the wasm build behind the AudioWorklet) has **no worker
pool and cannot have one**: DSP threads mean wasm threads, wasm threads mean
`SharedArrayBuffer`, and `SharedArrayBuffer` is only exposed to a document that
is **cross-origin isolated** (`Cross-Origin-Opener-Policy: same-origin` plus
`Cross-Origin-Embedder-Policy: require-corp`). A clausters component embeds on
pages we do not control the headers of — a documentation site, a notebook — so
it cannot ask its host for them. This is the same requirement that keeps the
browser transport on the MessagePort (`docs/decisions.md`, "The browser engine
is one wasm instance inside the AudioWorklet").

So in a tab `--workers` has no counterpart, `Session.embed` takes no `workers`
argument, and **`/group_parallel groupID 1` is accepted and serializes** — the
group is marked, remembered and reported by `/group_queryTree` exactly as it is
natively, and its children run in child order. That is the `workers = 0` path
the native server also takes by default, and because stages are bit-identical
to sequential execution by construction, the samples are the ones the flag
promises either way. What a tab does not get is the wall-clock time.
