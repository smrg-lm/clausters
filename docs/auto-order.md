# Auto-sorted groups (`/group_sortMode`, `/group_queryTree`, `/group_dumpGraph`)

In scsynth, execution order is the client's problem: a node reading an audio bus must be placed *after* the nodes writing it, by hand, with add actions and `/node_before`/`/node_after` — get it wrong and you hear silence or a one-block delay. Clausters can instead infer the dependency graph **from the bus connections themselves** and keep a group sorted automatically, so groups behave like the channels of a multitrack editor: drop nodes in, the server wires the order.

## Commands

```text
/group_sortMode  groupID mode      # 1 = auto-sort, 0 = back to manual
/group_queryTree [groupID] [detail]  →  /group_queryTree.reply  (scsynth format at detail 0/1)
/group_dumpGraph [groupID]         →  /group_dumpGraph.reply  (debug string)
```

- **`/group_sortMode groupID 1`** sorts the group's children right away and re-sorts on every change that can affect the order: a node added or removed, a def's bus retargeted via `/node_set`, a subtree moved in. The root group (0) is allowed. Ordering there is the group's job now, and `mode 0` hands it back: a manual move whose destination is an auto group replies `/fail`, unless it is `/node_before`, `/node_after` or `/node_order` beside a sibling and **the buses leave the order of the two open**. That is the case of a chain of inserts, which all read and replace one bus, so nothing but the client knows which is heard first. Moving a node *out* of one is allowed by any of them, and the group re-sorts what is left. All of it is schedulable in timed bundles and usable in NRT scores.
- **`/group_sortMode groupID 2`** leaves the order to the client, as mode 0 does, and records that it **is the signal's**: nothing is sorted and every manual move is allowed, and the paths of the group and of everything under it are [compensated for their latency](#server-delay-compensation) as a sorted group's are. It is for a group whose order whoever built it already keeps right, where sorting on every note would be work for nothing. `group.compensate()` in both clients.
- Both clients spell it as a verb on the group — `group.auto_order()` in Python, `group.autoOrder()` in TypeScript, either with `False`/`false` to hand the order back. The manual moves this replaces are verbs there too, for the groups that keep their order by hand: `before`, `after` and `order` on a node, `head` and `tail` on a group. `Group.parallel` is its pair: the same analysis, read for *what can run at once* rather than *in what order* (see [`parallel.md`](parallel.md)).
- **`/group_queryTree [groupID = 0] [detail = 0]`** replies with the scsynth-style tree listing: `detail`, the group, its child count, then depth-first per node the ID and child count (`-1` marks a synth), the synth's def name, and — from `detail = 1` — control count and (name, value) pairs (`detail = 2` appends the full node record; see [`schemas.md`](schemas.md)).
- **`/group_dumpGraph [groupID = 0]`** replies with a human-readable view of what the analysis inferred: per child, the buses read and written and whether it is `dynamic` (see below), followed by the global planned compensation delays and excluded boundaries.
- **Which mode a group is in is readable as data**, not only out of that string: a group's record carries its sort mode and whether it is parallel, in `/node_query.reply` and in `/group_queryTree.reply` at `detail = 2`. Both clients surface them on the node record (`info.auto_order` / `info.autoOrder`, `info.compensated`, `info.parallel`) and print them on a group's line — `group 1000 "mixer" (auto, parallel)`. That is how a client that has both ways of ordering says which one it is looking at, instead of finding out from a `/fail` on a manual move.

## How the analysis works

Per def, the server records which audio buses each node **reads** (`In`, a Faust def's `in..in+inputs`) and **writes** (`Out`, `ReplaceOut`, a Faust def's `out..out+outputs`), and which **control** buses it reads (`InCtl`, and every control mapped to a control bus with `/node_map` or a GraphDef member's `maps`) and writes (`OutCtl`). The two kinds are kept apart -- audio bus 5 and control bus 5 are different buses -- and both are edges: a node reading a control bus before its writer ran reads the value of the block before, which is what a curve read by a note, or a pitch made from a bend, cannot afford.

- A bus index that is a **constant or a control** is static. Controls use the node's current value — an `/node_set` on a control used as a bus index re-analyzes and re-sorts on the spot, and so does a map made or cleared, audio or control.
- So is a bus index that is **arithmetic over constants and controls** — a binary op of them (`BinaryOpUGen`, or its aliases `Add`, `Sub`, `Mul`), nested as deep as it goes. That is how a def with one `out` control writes its second channel (`out + 1`): the value is worked out from the node's current controls, and a `/node_set` on any control in it re-analyzes.
- A bus index computed by any other **signal** (a UGen wire) cannot be analyzed: the node is marked **dynamic** and acts as a conservative barrier — it keeps its position and nothing is sorted across it.

A node that writes a bus another reads must run first; that is the whole DAG. `ReplaceOut` counts as read+write (it consumes what is on the bus), so an insert fx (`In 16 … ReplaceOut 16`) lands after the sources summing into 16 and before the readers; a Faust def or a plugin whose `out` is its `in` is one too. Pure summing writers to the same bus get no edge between each other — mixing commutes.

Two things the sort deliberately does **not** do:

- **Cycles are not "solved".** Legitimate feedback (read-before-write across two nodes) means one block (64 samples) of feedback delay — exactly like a return send in a multitrack editor. The reader has to be `InFeedback`, which takes the last block's samples where the bus is not written yet; an `In` reads silence there. So the sort opens the loop at a node that reads what it waits for with an `InFeedback` or from a control bus, where there is one, and every other read of the loop is of this block; where there is none the nodes keep their current relative order. What only reads what a loop makes stays after it. A node freed that both read and wrote a bus sorts its group again, since it may have been what closed the cycle. Chained insert fx on one bus are a cycle by this definition too, and they correctly keep their insertion order; the members of a GraphDef are inserted in the order the def declares them, synths and nested graphs alike.
- **Nothing crosses a dynamic barrier**, even when the static part of the graph would want to. If you need dynamic bus routing *and* auto-sorting, isolate the dynamic node in its own (manual) group.

Sorting is per group, treating each child as a unit: a child *group* counts as the union of its whole subtree's reads/writes. Nested auto groups sort themselves independently.

## Mechanics and caveats

Everything runs on the network thread against a mirror of the node tree; re-sorts reach the audio thread as ordinary node moves. The engine retains the ordering mode to validate its compensation snapshot; dependency analysis remains off RT. The mirror reflects commands **as sent**: messages inside a not-yet-fired timed bundle are mirrored immediately, so `/group_queryTree` can briefly show a future state, and a re-sort racing a scheduled bundle converges at the next change. Order inside an auto group is a *consequence* of the analysis — clients should stop carrying add-action logic for ordering and just use `head`/`tail`.

The client's example `clients/python/examples/basics/nodes.py` goes through it: four voices and the mixer that reads them, added in the wrong order, silent in a manual group, heard the moment `/group_sortMode 1` arrives, with the tree printed before and after and the inferred graph at the end.

## Server delay compensation

Where the server knows the order to be the signal's, because it sorts the group
or because the client says so (`/group_sortMode` 1 and 2), it also aligns the
paths: a node's
`SynthNode::latency()` adds intrinsic processing latency, regardless of its def
family. The shorter writer contributions are delayed before bus summation,
and a processor's main and sidechain inputs are aligned before it processes.
Nested groups in one such domain participate in one global plan. The same
mechanism aligns SynthDef convolution and isolated plugins, and an effect that
is an insert, reading a bus and replacing what is on it (`In` and `ReplaceOut`
on one bus), is a path like any other.

A **control** waits for the sound it is for: a node whose input is late reads as
late the control buses that a node of the same order writes, by `InCtl`, by
`LagIn` or by a control mapped to the bus. A curve read at the transport's
position is so applied to what was played there. No sound waits for a control,
and what a client sets with `/bus_set` or `/node_set` is applied at once.

A **node freed** is heard to its end: what it wrote and was still waiting sounds
after it, so a click shorter than the delay is heard whole. A stop of the
transport that governed it holds it with the rest.

Everything heard is then late by the longest path. An end mark
(`/transport_end`) stops the transport that much later, so what is heard ends
on the mark, and a transport located while it is stopped starts clean: what the
delays held was played from where it was. A `Pause` does not pause a node whose
latency the others are delayed for, since what passes it by would come out
early; `/node_run` does.

Manual group boundaries, a bus summed into after it was read and their
connected sums remain uncompensated. A bus that is written and never read, as
what a device plays, joins nothing, and neither does a node outside that only
reads a sum, as a recorder or a meter at the root: it hears what was aligned
without it. Signal-driven bus indices suspend the
global plan because their routing is unknown. Musical delays remain what the
author requested. `/group_dumpGraph` reports the planned delays in samples and
exclusions. Plans and buffers are prepared off the callback and retired outside
RT; an unchanged path retains its history. See
[the design rationale](model-vs-daw.md#general-server-delay-compensation) for the
full contract and `cargo run --example delay_compensation` for a dry/convolved
impulse comparison in manual and automatic groups.
