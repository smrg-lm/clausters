---
name: api-exploration
description: How to look for faults in the Clausters server from the side of the programs that drive it, without anybody listening — random walks of OSC commands held against rules that are always true (what the server says of the node tree is what the engine runs, what sounds is what the commands ask for, a refused command changes nothing, what was allocated comes back), hostile arguments, every UGen at the ends of its inputs, events at exact samples, and every way of launching it (flags, configuration files, limits at their edges, a restart over its store), with the scripts that boot a silent server, replay a walk and shorten a failing one. Consult when asked to explore, bug-hunt or stress the server, a protocol or a configuration, before a release, after a change to the command translator, the engine's queues, the node tree, a buffer job or a boot flag, and when a fault of the server needs its shortest steps. The windowed applications are app-exploration's; writing the test a fault ends in is audio-testing's.
---

# Finding what a program would find

The applications are looked at through their windows ([[app-exploration]]). A server is used by programs, which send what nobody typed: thousands of commands, in any order, with ids used again and arguments computed wrong. So what looks for its faults here is a program too. No model runs while a walk does, and a walk costs none of the reader's plan.

## Before starting

`app-exploration`'s `setup.sh` makes `target/explore/`: the Python with what the scripts import, the client's library, and the stand-in for the sound card. The server under test is a build copied to `target/explore/bin/NAME` and named with `--server NAME` (`server` without it), so which build a fault is in is a fact and not a guess:

```sh
CARGO_INCREMENTAL=0 nice cargo build -j 10 --target-dir target/explore/build
cp target/explore/build/debug/clausters target/explore/bin/server
```

**Use a debug build to find and a release one to confirm.** The debug build stops on an overflow the release one wraps around; what reaches the reader is what the release one does.

`rig.py` boots a server that **makes no sound** and touches nothing of the reader's: a null card with a real clock, no desktop audio in its environment, a home, a store and a port of its own, and a ceiling on its memory, so a command that asks for all of it ends the server and not the desktop. Keep every new script on it. Run three or four servers at once and no more.

## The walks

```sh
A=.agents/skills/api-exploration; PY=target/explore/venv/bin/python
$PY $A/tree_walk.py tree-1 1 150                 # session, seed, commands
$PY $A/shrink.py tree_walk.py tree-1              # the shortest steps that still fail
```

| Script | What it does | What it is held against |
|---|---|---|
| `tree_walk.py` | nodes, groups, graphs, controls, maps, orders, timed bundles | a model, the tree the server reports, what a bus ends at, the count the engine reports, the same commands rendered offline |
| `buffer_walk.py` | every buffer command, with files | a model of the samples |
| `time_walk.py` | events, a transport's plays, stops, loop and end, and a lane, at exact samples | the signal they should make, sample by sample |
| `ugen_walk.py` | every UGen of the catalog with its defaults and with hostile inputs | the server lives, its neighbours sound the same, a block takes less than it lasts |
| `storm.py` | every command with wrong counts, types, sizes and names | the server lives and answers |
| `boot_walk.py` | every way of launching it | what was asked for is what runs, or it is refused in words |

Each script's docstring states its rules and its options. `tree_walk.py` and `time_walk.py` take `--flags`, so the same walk runs on a server launched another way: with no workers and with many, with few buses, with small tables. **A launch option is tested by what it must not change as much as by what it changes.**

- **A rule compares two things made by different routes.** The server keeps two trees, the one its network thread answers from and the one the engine plays, and the worst faults are where they part: `/group_queryTree` against itself passes while a node nobody can address goes on sounding. The other route is the sound, or the engine's own count in `/server_status`.
- **What a synth does is made to be read.** The defs are affine (`in * a + b`, written over the bus), so the number a bus ends at says which synths ran, in what order and with what values. A sine would say that something sounded.
- **A failure is first a fault of the model.** Read the reference before calling it the server's: a note released by a loop's wrap and a fallback bus are written rules. Correct the model, never widen the tolerance.
- **A known fault hides the next.** Once one is written down, leave out what meets it (`--without`, each script says its words) and run fresh seeds; take the exclusion away when the fault is fixed. An exclusion nobody removes is a hole in the walk.
- **Count what a walk really did.** One whose commands are mostly refused passes everything; each prints how many were taken.

## The limits

A limit is right when four things hold, and `boot_walk.py` asks each: the last one that fits works; the one past it is refused, in words that name the limit; the refusal leaves the server as it was; and freeing gives the room back. The third is the one that fails, because the size is checked in one place and the books are kept in another.

## What happens to a finding

As in [[app-exploration]] ("What happens to a finding"), with two differences. **Reproduce it on a fresh server with the fewest commands**, since a server that already went wrong once reports the consequences as faults of their own. And **say who meets it**: a command no client builds that ends the server is less than an everyday one that answers something false, and more than a wording.

## What this does not see

- **Sound**: whether a UGen sounds right is [[audio-testing]]'s, against the analytic answer. Here it only has to be finite and harmless.
- **The real card**: its bursts, its drops, a device that goes away, one that changes its rate.
- **Plugins, MIDI ports and third-party files**, which the scripts leave out.
- **Load over hours.** A leak shows as a table that fills only if the table is made small first.

Say these in the report, so that what was not looked at is not read as found clean. Then see that no server is left running, and remove the sessions' folders by their names once the findings are written down.
