// The `Server` end to end against a real `clausters --ws` server.
//
// The WS half of W1's acceptance: define a def and play it, with `/server_sync`
// ordering and a queryable result -- both families, since a native server is
// the only one that has the Faust JIT (the in-page engine is the
// `synth,embed` build). Nothing here names the carrier: the same `Server`
// runs over `pageConnection()` in `tests/client.html`, which covers the
// in-page half.
//
// Needs the debug server built (`cargo build` at the workspace root) and the
// core wasm staged (`./build.sh`). Skips (does not fail) when the binary is
// missing, so `npm test` stays runnable from a source tree without a build.
//
// Each test spawns its own server, on its own `--port` (the base OSC port,
// UDP and TCP alike) as well as its own `--ws`, so the suites no longer
// contend for a machine-wide 57110. `npm test` still passes
// `--test-concurrency=1`: what remains shared is the audio device, which the
// servers open one stream each into, and the wall-clock cost of spawning
// several at once -- not a port. Lifting it is a measurement, not a fix.

import assert from "node:assert/strict";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { setTimeout as sleep } from "node:timers/promises";
import { hasServer, withServer as withWsServer } from "./ws-server.ts";

import { loadCore } from "../src/base/core.ts";
import { Bus } from "../src/defs/bus.ts";
import { Buffer } from "../src/defs/buffer.ts";
import { AddAction, Group, Synth, Voices } from "../src/defs/node.ts";
import { Event } from "../src/seq/event.ts";
import { Automation } from "../src/document.ts";
import { formatLoad, formatMidiBinding, loadName, Server } from "../src/defs/server/index.ts";
import { SynthDef } from "../src/defs/synthdef.ts";
import { FaustDef } from "../src/defs/faustdef.ts";
import { GraphDef } from "../src/defs/graphdef.ts";
import * as sig from "../src/defs/signals.ts";
import { CommandError } from "../src/errors.ts";
import {
    control, conv, dc, DoneAction, Env, envGen, out, partconvFrames, rlpf, saw, sine,
    whiteNoise,
} from "../src/defs/ugens/index.ts";

const wsPort = 57988; // out of the default range, one per suite
// The server's own base OSC port (`--port`): UDP and TCP alike. Distinct
// per suite, so these servers are independent processes rather than one
// machine-wide singleton.
const udpPort = 57888;

await loadCore();

/** A server on this suite's ports, for one test. */
function withServer(body: (server: Server) => Promise<void>): Promise<void> {
    return withWsServer({ udp: udpPort, ws: wsPort }, body);
}

test("attach sizes its allocators from the running server", {
    skip: !hasServer,
}, async () => {
    await withServer(async (server) => {
        const info = await server.queryInfo();
        assert.equal(server.sizing.audioBuses, info.audioBuses);
        assert.equal(server.sizing.controlBuses, info.controlBuses);
        assert.equal(server.sizing.maxBuffers, info.maxBuffers);

        // The allocators hand out of the space those sizes describe: audio
        // buses start above the hardware outputs, control buses at 0.
        const audio = Bus.audio(2, { server });
        assert.equal(audio.index, info.channels);
        assert.equal(audio.channels, 2);
        assert.equal(Bus.control(1, { server }).index, 0);

        // A freed run is reusable -- the registry invariant. Reuse is not
        // *immediate* (the scan hint rotates on, so a freshly released run is
        // not handed straight back), so what it guarantees is that the space
        // does not leak: cycling far past its width keeps succeeding.
        audio.free();
        assert.equal(server.audioBuses.inUse, 0);
        for (let i = 0; i < info.audioBuses; i++) {
            Bus.audio(2, { server }).free();
        }
        assert.equal(server.audioBuses.inUse, 0);
    });
});

test("a SynthDef is defined, played, set and freed", { skip: !hasServer }, async () => {
    await withServer(async (server) => {
        const freq = control("freq", 440.0);
        const amp = control("amp", 0.1);
        const gate = control("gate", 1.0);
        const def = new SynthDef(
            "ts_beep",
            out(
                0.0,
                sine(freq)
                    .mul(amp)
                    .mul(envGen(Env.asr(0.01, 1.0, 0.1), {
                        gate,
                        doneAction: DoneAction.FREE_SELF,
                    })),
            ),
        );

        // Fire-and-forget plus the barrier: the ordering discipline the
        // asynchronous def path exists for.
        await def.send(server, { wait: false });
        await server.sync();

        const defs = await server.queryDefs(["ts_beep"]);
        assert.equal(defs.length, 1);
        assert.equal(defs[0]!.family, "synth");
        assert.deepEqual(
            defs[0]!.controls.map((c) => c.name).sort(),
            ["amp", "freq", "gate"],
        );

        const synth = new Synth("ts_beep", { freq: 220.0, amp: 0.05 }, { server });
        await server.sync();

        // It is in the tree, under the root, with the controls it was given.
        const info = await synth.info();
        assert.equal(info.isGroup, false);
        assert.equal(info.defname, "ts_beep");
        assert.equal(info.parent, 0);
        assert.equal(info.controls?.freq, 220.0);

        // The tree agrees, and so does the def count in /server_status -- the live
        // node/UGen counters are the audio thread's own, published a poll
        // window behind, so the tree is what a just-sent command is read
        // back from.
        const tree = await server.queryTree();
        assert.deepEqual(tree.children?.map((c) => c.id), [synth.id]);
        assert.ok((await server.status()).defs >= 1, "the def is loaded");

        synth.set({ freq: 330.0 });
        await server.sync();
        assert.equal((await synth.info()).controls?.freq, 330.0);

        synth.free();
        await server.sync();

        // The tree is back to the bare root group.
        const empty = await server.queryTree();
        assert.equal(empty.id, 0);
        assert.deepEqual(empty.children, []);
    });
});

test("the load reads one row per role and differences its own window", {
    skip: !hasServer,
}, async () => {
    await withServer(async (server) => {
        // The server's counters are cumulative since boot, so the first call
        // only sets this client's baseline and the second one reports the
        // share of the interval between them.
        const first = await server.load();
        const roles = first.map((row) => row.role);
        assert.ok(roles.includes("audio"), `roles: ${roles.join(", ")}`);
        assert.ok(roles.includes("net"), `roles: ${roles.join(", ")}`);
        assert.ok(roles.includes("nrt"), `roles: ${roles.join(", ")}`);
        assert.ok(first.every((row) => row.share === undefined));

        await sleep(200);
        const second = await server.load();
        const audio = second.find((row) => row.role === "audio")!;
        assert.ok(audio.calls > 0, "the callback ran blocks");
        assert.ok(audio.share !== undefined && audio.share >= 0);
        const before = first.find((row) => row.role === "audio")!;
        // A server process has a clock, so its seconds are readings.
        assert.ok(audio.busy !== null && before.busy !== null, "a timed server");
        assert.ok(audio.busy >= before.busy, "busy time never goes back");

        assert.equal(formatLoad(second).split("\n")[0], "server load");
        assert.equal(loadName({ role: "dsp", index: 2, busy: 0, calls: 0 }), "dsp 2");
    });
});

test("the example's voice def compiles and its gate releases it", {
    skip: !hasServer,
}, async () => {
    await withServer(async (server) => {
        // The graph examples/basics/synth.html builds, kept honest here: a resonant
        // filter given its resonance as a Q, under an ADSR whose gate is a
        // plain control (a `tr` one would reset itself and release the note
        // the instant it opened).
        const freq = control("freq", 220.0);
        const cutoff = control("cutoff", 1200.0, { lag: 0.05 });
        const amp = control("amp", 0.2);
        const gate = control("gate", 1.0);
        const voice = rlpf(saw(freq), cutoff, { q: 6.0 })
            .mul(amp)
            .mul(envGen(Env.adsr(0.01, 0.15, 0.6, 0.3), {
                gate,
                doneAction: DoneAction.FREE_SELF,
            }));
        await new SynthDef("ts_voice", out(0.0, voice), out(1.0, voice)).send(server);

        // A Q of 6 reaches the wire as its reciprocal, the rq the server takes.
        const rq = new SynthDef("q", out(0.0, rlpf(saw(110.0), 800.0, { q: 4.0 })))
            .spec()
            .ugens.find((u) => u.kind === "RLPF")!;
        assert.deepEqual(rq.inputs[2], { const: 0.25 });

        const note = new Synth("ts_voice", { freq: 330.0 }, { server });
        await server.sync();
        assert.equal((await note.info()).defname, "ts_voice");

        // Dropping the gate hands the node's life to the envelope.
        note.set({ gate: 0.0 });
        await server.sync();
        for (let i = 0; i < 40; i++) {
            if ((await server.queryTree()).children?.length === 0) break;
            await sleep(25);
        }
        assert.deepEqual(
            (await server.queryTree()).children,
            [],
            "the release freed the node",
        );
    });
});

test("a node id returns to the registry when its /node_end arrives", {
    skip: !hasServer,
}, async () => {
    await withServer(async (server) => {
        await new SynthDef("ts_quiet", out(0.0, sine(1.0).mul(0))).send(server);
        const first = new Synth("ts_quiet", undefined, { server });
        assert.equal(server.nodes.inUse, 1);
        first.free();
        // Freeing does not release the id: it stays tracked until the server
        // confirms the death with /node_end, which is what the registry listens
        // for. (Releasing at send time could re-hand an id whose node is
        // still alive on the server.)
        await server.sync();
        for (let i = 0; i < 40 && server.nodes.inUse > 0; i++) await sleep(25);
        assert.equal(server.nodes.inUse, 0, "the /node_end recycled the id");
    });
});

test("a UGen's refusal reaches the console as a warning", {
    skip: !hasServer,
}, async () => {
    await withServer(async (server) => {
        // A kernel of four partitions into a Conv that holds two: the server
        // plays silence and pushes /node_fault, which the client warns.
        const warned: string[] = [];
        const original = console.warn;
        console.warn = (...line: unknown[]) => void warned.push(line.join(" "));
        try {
            const ir = await Buffer.alloc(1000, 1, { server });
            const kernel = await Buffer.alloc(partconvFrames(1000, 512), 1, { server });
            await kernel.gen("prepare_partconv", [["i", 512], ["i", ir.bufnum]]);
            await new SynthDef(
                "ts_conv",
                out(0.0, conv(whiteNoise(), kernel.bufnum, { fftSize: 512, partitions: 2 })),
            ).send(server);
            new Synth("ts_conv", undefined, { server });
            for (let i = 0; i < 80 && warned.length === 0; i++) await sleep(25);
        } finally {
            console.warn = original;
        }
        assert.ok(
            warned.some((w) => w.includes("has 4 partitions and this Conv holds 2")),
            warned.join("\n"),
        );
    });
});

test("a FaustDef is JIT-compiled and played", { skip: !hasServer }, async () => {
    await withServer(async (server) => {
        const freq = sig.hslider("freq", 440.0, 20.0, 2000.0, 0.01);
        const amp = sig.hslider("amp", 0.1, 0.0, 1.0, 0.001);
        const phasor = sig.rec((s) => {
            const next = s.add(freq.div(sig.sr()));
            return next.sub(next.floor());
        });
        const def = FaustDef.fromSignals(
            "ts_tone",
            sig.sin(phasor.mul(2.0 * sig.PI)).mul(amp),
        );
        assert.deepEqual(def.controlNames(), ["freq", "amp"]);

        await def.send(server);

        const defs = await server.queryDefs(["ts_tone"]);
        assert.equal(defs[0]!.family, "faust");

        const synth = new Synth("ts_tone", { freq: 330.0 }, { server });
        await server.sync();
        assert.equal((await synth.info()).defname, "ts_tone");
        synth.free();
    });
});

test("a GraphDef instantiates as a wired group driven through its surface", {
    skip: !hasServer,
}, async () => {
    await withServer(async (server) => {
        const level = control("level", 0.1);
        await new SynthDef("ts_src", out(control("out", 0.0), sine(220.0).mul(level))).send(server);
        await new SynthDef(
                "ts_sink",
                out(control("out", 0.0), sine(1.0).mul(0.0)),
            ).send(server);

        const g = new GraphDef("ts_chain");
        const bus = g.bus("mix");
        const src = g.add("ts_src", { out: bus, level: 0.2 });
        g.add("ts_sink", { in: bus, out: "OUT" });
        g.port("gain", [src.control("level")], 0.5);
        await g.send(server);

        const instance = Group.graph("ts_chain", { gain: 0.3 }, { server });
        await server.sync();

        // The instance is a group holding the members the def named.
        const info = await instance.info();
        assert.equal(info.isGroup, true);
        const tree = await server.queryTree(instance);
        assert.equal(tree.children?.length, 2);

        // The surface is what drives it -- the private member ids never appear.
        instance.set({ gain: 0.1 });
        await server.sync();

        instance.free();
        await server.sync();
        assert.deepEqual((await server.queryTree()).children, []);
    });
});

test("a def the server rejects comes back as a CommandError", {
    skip: !hasServer,
}, async () => {
    await withServer(async (server) => {
        await assert.rejects(
            FaustDef.fromSource("ts_broken", "process = @@@;").send(server),
            CommandError,
        );
        // The failure is per-command: the server is still usable after it.
        await new SynthDef("ts_after", out(0.0, sine(440.0))).send(server);
        assert.equal((await server.queryDefs(["ts_after"]))[0]!.family, "synth");
    });
});

test("the UGen catalog names its inputs and its rates", {
    skip: !hasServer,
}, async () => {
    await withServer(async (server) => {
        const all = await server.queryUgens();
        assert.ok(all.length > 0, "a build with the synth feature has UGens");

        // Asking for kinds by name details exactly those.
        const [sine] = await server.queryUgens(["Sine"]);
        assert.equal(sine!.name, "Sine");
        assert.ok(sine!.rates.includes("ar"));
        assert.equal(sine!.inputs[0]!.name, "freq");
        assert.equal(sine!.inputs.length, sine!.arity);

        // A variadic kind reports -1 and names only its fixed head.
        const [env] = await server.queryUgens(["EnvGen"]);
        assert.equal(env!.arity, -1);
        assert.ok(env!.inputs.length > 0);
    });
});

test("buffers allocate, generate and free through the pool", {
    skip: !hasServer,
}, async () => {
    await withServer(async (server) => {
        const buf = await Buffer.alloc(1024, 1, { server });
        assert.equal(server.buffers.inUse, 1);

        const queried = await buf.info();
        assert.equal(queried.frames, 1024);
        assert.equal(queried.channels, 1);

        // The server's own list of what is allocated, which is where a
        // buffer this client never allocated would show up too.
        const listed = await server.queryBuffers();
        const mine = listed.find((b) => b.bufnum === buf.bufnum);
        assert.ok(mine, "the allocated buffer is in /buffer_query's list");
        assert.equal(mine.frames, 1024);
        assert.equal(mine.channels, 1);

        // `sine1` takes its flag word first (1 = normalize, 2 = wavetable),
        // as an int -- the tagging rule sends an integral number as one.
        await buf.gen("sine1", [3, 1.0, 0.5, 0.25]);
        buf.free();
        assert.equal(server.buffers.inUse, 0);
    });
});

test("control buses carry a value both ways", { skip: !hasServer }, async () => {
    await withServer(async (server) => {
        const bus = Bus.control(1, { server });
        bus.set(0.25);
        assert.equal(await bus.get(), 0.25);
    });
});

test("the shared transport is defined, read, rolled and located", {
    skip: !hasServer,
}, async () => {
    await withServer(async (server) => {
        // Nothing is defined until a conductor sets the grid -- but the
        // transport itself is there from boot, so the *state* answers with its
        // grid fields null while `transport()` (the grid alone) answers null.
        assert.equal(await server.transport(), null);
        const bare = await server.transportState();
        assert.equal(bare.originSample, null);
        assert.equal(bare.tempo, null);
        assert.equal(bare.playing, false);
        assert.equal(bare.group, null);

        await server.setTransport(0, 2.0);
        const grid = await server.transport();
        assert.deepEqual(grid, { originSample: 0, tempo: 2.0 });

        // Setting the grid leaves it stopped at 0, with no group bound.
        const fresh = (await server.transportState())!;
        assert.equal(fresh.playing, false);
        assert.equal(fresh.position, 0.0);
        assert.equal(fresh.group, null);

        await server.transportLocate(8.0);
        assert.equal((await server.transportState())!.position, 8.0);

        // Play from an explicit position, then stop: the position holds.
        await server.transportPlay(4.0);
        const rolling = (await server.transportState())!;
        assert.equal(rolling.playing, true);
        assert.equal(rolling.position, 4.0);
        await server.transportStop();
        const stopped = (await server.transportState())!;
        assert.equal(stopped.playing, false);
        assert.equal(stopped.position, 4.0);
    });
});

test("a governed group freezes the transport clock", { skip: !hasServer }, async () => {
    await withServer(async (server) => {
        const governed = new Group({ server });
        await server.setTransport(0, 2.0);
        await server.transportGroup(governed);
        assert.equal((await server.transportState())!.group, governed.id);

        // Bound and stopped: the transport clock is frozen, so two reads
        // spanning real time report the same sample. The device clock, which
        // never stops, is what `/clock_query` reads.
        await server.transportPlay();
        await sleep(120);
        await server.transportStop();
        const first = (await server.transportState())!.transportSample;
        assert.ok(first > 0, "the transport clock advanced while rolling");
        await sleep(120);
        assert.equal((await server.transportState())!.transportSample, first);

        // A resume moves it again.
        await server.transportPlay();
        await sleep(120);
        assert.ok((await server.transportState())!.transportSample > first);

        // `null` unbinds -- and thaws whatever it governed.
        await server.transportGroup(null);
        assert.equal((await server.transportState())!.group, null);
        governed.free();
    });
});

test("a chain of spans is played in its order, on and back", { skip: !hasServer }, async () => {
    await withServer(async (server) => {
        const governed = new Group({ server });
        await server.transportGroup(governed);
        await server.transportChain([[0, 4_800], [96_000, 100_800], [48_000, 52_800]]);
        assert.deepEqual((await server.transportState()).loop, [96_000, 4_800], "the jump ahead");
        await server.transportEnd(52_800, 0);
        await server.transportPlay();
        await sleep(600);
        const ended = await server.transportState();
        assert.equal(ended.playing, false, "past the last span");
        assert.equal(ended.positionSample, 0, "and went back");
        await server.transportChain();
        assert.equal((await server.transportState()).loop, null);
        await server.transportEnd();
        await server.transportGroup(null);
        governed.free();
    });
});

test("the end mark stops a rolling transport and goes back", { skip: !hasServer }, async () => {
    await withServer(async (server) => {
        const governed = new Group({ server });
        await server.transportGroup(governed);
        await server.transportEnd(200);
        assert.deepEqual((await server.transportState()).end, [200, null]);
        // A tenth of a second at 48 kHz, going back to the start.
        await server.transportEnd(4_800, 0);
        assert.deepEqual((await server.transportState()).end, [4_800, 0]);
        await server.transportPlay();
        await sleep(400);
        const ended = await server.transportState();
        assert.equal(ended.playing, false, "the engine stopped on the mark");
        assert.equal(ended.positionSample, 0, "and went back");
        await server.transportEnd();
        assert.equal((await server.transportState()).end, null);
        await server.transportGroup(null);
        governed.free();
    });
});

test("an event lane is made on its transport, set, amended and freed", { skip: !hasServer }, async () => {
    await withServer(async (server) => {
        const one = server.transportAt(1);
        const governed = new Group({ server });
        await one.group(governed);
        await one.laneNew(7, governed);
        await server.laneSet(7, { notes: [[0, 4_800, "default", { freq: 440 }, "gate"]] });
        await server.laneAmend(7, {
            notes: [
                [0, 9_600, "default", { freq: 330 }, "gate", null, 0],
                [9_600, 12_000, "default", { freq: 440 }, "gate", null, 1],
            ],
        });
        await server.laneAmend(7, { removed: [1] });
        await assert.rejects(server.laneAmend(7, { removed: [1] }), CommandError, "it is gone");
        await one.play();
        await sleep(50);
        await one.pause();
        await server.laneFree(7);
        await assert.rejects(server.laneSet(7, {}), CommandError, "a freed lane is not there");
        await one.group(null);
        governed.free();
    });
});

test("each transport rolls on its own, as the object transportAt answers", {
    skip: !hasServer,
}, async () => {
    await withServer(async (server) => {
        assert.equal(server.transportAt(0).id, 0, "the one the server's own methods address");
        assert.equal(server.transportAt(1), server.transportAt(1), "one transport, one object");
        const one = server.transportAt(1);
        assert.ok(one.id === 1 && one.server === server);
        assert.equal((await server.queryInfo()).transports, 16, "the default boot");

        const governed = new Group({ server });
        await one.group(governed);
        await one.locateSample(4_800);
        await one.play();
        await sleep(120);
        const rolling = await one.state();
        assert.equal(rolling.transport, 1);
        assert.equal(rolling.group, governed.id);
        assert.ok(rolling.playing && rolling.positionSample > 4_800, "transport 1 rolls");

        const zero = await server.transportState();
        assert.equal(zero.transport, 0);
        assert.equal(zero.group, null, "transport 0 has no group");
        assert.equal(zero.playing, false, "and nothing rolled it");
        assert.equal(zero.positionSample, 0);

        // One group, one transport -- governed or following.
        await assert.rejects(server.transportGroup(governed), CommandError);
        const output = new Group({ server });
        await one.follow(output);
        assert.equal((await one.state()).follow, output.id);
        await assert.rejects(server.transportFollow(governed), CommandError);
        await one.follow(null);
        output.free();
        assert.equal((await one.state()).fade, 0, "no ramp by default");
        await one.fade(240);
        assert.equal((await one.state()).fade, 240);
        await one.fade(0);
        await assert.rejects(server.transportAt(99).play(), CommandError);

        await one.pause();
        await one.group(null);
        governed.free();
    });
});

test("/sched_atTransport verifies the axis it is told", { skip: !hasServer }, async () => {
    await withServer(async (server) => {
        await new SynthDef("ts_hold", out(0.0, sine(control("freq", 220.0)).mul(0.0)))
            .send(server);
        const governed = new Group({ server });
        await server.setTransport(0, 2.0);
        await server.transportGroup(governed);

        // A message aimed inside the governed subtree rides the transport
        // axis, which is what the declaration claims.
        const inside = server.nodes.alloc();
        await server.schedAtTransport(0, [
            ["/synth_new", "ts_hold", ["i", inside], ["i", 0], ["i", governed.id]],
        ]);

        // One aimed outside it does not, and the server says so rather than
        // playing the bundle on the wrong clock.
        const outside = server.nodes.alloc();
        await assert.rejects(
            server.schedAtTransport(0, [
                ["/synth_new", "ts_hold", ["i", outside], ["i", 0], ["i", 0]],
            ]),
            CommandError,
        );

        await server.transportGroup(null);
        governed.free();
    });
});

test("a buffer is written to a file and read back into another", {
    skip: !hasServer,
}, async () => {
    await withServer(async (server) => {
        const dir = await mkdtemp(join(tmpdir(), "clausters-ts-"));
        try {
            const source = await Buffer.alloc(1024, 1, { server });
            await source.gen("sine1", [1, 1.0]);
            const path = join(dir, "wave.wav");
            // Float samples, so the round trip is exact rather than quantized
            // to the int16 default.
            await source.write(path, { sampleFormat: "float" });

            // `readInto` keeps the target's shape, where `Buffer.read`
            // allocates one to fit the file.
            const target = await Buffer.alloc(1024, 1, { server });
            await target.readInto(path);
            assert.deepEqual(
                Array.from(await target.getSamples({ count: 64 })),
                Array.from(await source.getSamples({ count: 64 })),
            );

            source.free();
            target.free();
        } finally {
            await rm(dir, { recursive: true, force: true });
        }
    });
});

test("a MIDI binding is made, mapped, read back and removed", {
    skip: !hasServer,
}, async () => {
    await withServer(async (server) => {
        server.midiBind(2, "default");
        server.midiMap(2, "cc74", "pan");
        server.midiBindZone(15, 3, "default");
        server.midiMap(15, "timbre", "slide", 71);
        server.midiBind(5, 3);
        // MIDI 2.0 packets: a note-on whose velocity word has its top bit set.
        server.midiUmp(0x4092_3c00, 0xc000_0000);
        const bindings = await server.midiQuery();
        assert.deepEqual([...bindings.keys()].sort((a, b) => a - b), [2, 5, 15]);
        const channel = bindings.get(2)!;
        assert.equal(channel.kind, "channel");
        assert.equal(channel.controls.cc74, "pan");
        assert.equal(channel.timbreCc, null);
        assert.equal(typeof channel.node, "number", "the node the binding made");
        assert.ok(channel.bus! >= 32, "on a bus of the bindings' half");
        const routed = bindings.get(5)!;
        assert.equal(routed.bus, 3);
        assert.equal(routed.node, null);
        assert.match(formatMidiBinding(routed), /^channel 5: bus 3/);
        const zone = bindings.get(15)!;
        assert.equal(zone.kind, "zone");
        assert.equal(zone.members, 3);
        assert.equal(zone.controls.timbre, "slide");
        assert.equal(zone.timbreCc, 71);
        assert.match(formatMidiBinding(zone), /^zone on 15 \(3 members\): default/);

        server.midiUnbind(2);
        server.midiUnbind(5);
        const left = await server.midiQuery([2, 15]);
        assert.deepEqual([...left.keys()], [15]);
    });
});

test("what comes in while a transport rolls is recorded as a MIDI file", {
    skip: !hasServer,
}, async () => {
    const dir = await mkdtemp(join(tmpdir(), "clausters-midi-"));
    try {
        await withServer(async (server) => {
            const path = join(dir, "take.mid");
            // a transport rolls once a group is bound to it
            await server.transportGroup(new Group({ server }));
            await server.midiRecord(7);
            await assert.rejects(server.midiRecord(7), /under way/);
            // before the transport rolls: not in the file
            server.midiUmp(0x2090_3264, 0x2080_3200);
            await server.transportPlay();
            await new Promise((done) => setTimeout(done, 100));
            server.midiUmp(0x2090_3c64);
            await server.sync();
            await server.midiRecordStop(7, path, { tempo: 1.5 });
            const file = await readFile(path);
            assert.equal(file.subarray(0, 4).toString("latin1"), "MThd");
            const strikes = [...file.keys()].filter((i) => file[i] === 0x90 && file[i + 2] === 0x64);
            assert.deepEqual(strikes.map((i) => file[i + 1]), [0x3c]);
            await server.midiRecord(8);
            await server.midiRecordStop(8);
            await assert.rejects(server.midiRecordStop(8), /no recording 8/);
        });
    } finally {
        await rm(dir, { recursive: true, force: true });
    }
});

test("a Voices node reads a bus, and an event on it is a note of it", {
    skip: !hasServer,
}, async () => {
    await withServer(async (server) => {
        const bus = server.eventBuses.alloc();
        assert.equal(bus, 0);
        const keys = new Voices("default", 4, { notes: bus }, { server });
        keys.voiceMap("cc74", "pan");
        server.busEvent(bus, { kind: "note_on", key: 69, velocity: 0.2, note_id: 1 });
        const first = new Event({ instrument: keys, midinote: 72, amp: 0.2, dur: 0.1 }).play(server);
        assert.equal(first.get("node"), keys.id);
        assert.equal(first.get("noteId"), 1);
        const second = new Event({ instrument: { node: keys.id }, continues: 1, held: true })
            .play(server);
        assert.equal(second.get("noteId"), 2);
        second.release();
        server.busEvent(bus, { kind: "note_off", key: 69, note_id: 1 });
        await server.sync();
        const info = await keys.info();
        assert.equal(info.exists, true, "one node, its voices inside it");
        assert.throws(
            () => new Event({ instrument: keys, automation: [new Automation({ target: { control: "amp" } })] })
                .play(server),
            /curves/,
        );
        keys.free();
        server.eventBuses.free(bus);
        assert.throws(() => server.eventBuses.free(bus), /double free/);
    });
});

test("everything a server sounds is recorded, wherever it is made", {
    skip: !hasServer,
}, async () => {
    const dir = await mkdtemp(join(tmpdir(), "clausters-recording-"));
    /** Until something is in the file, which the writer fills by itself. */
    const filled = async (path: string) => {
        for (let k = 0; k < 500; k++) {
            const held = await readFile(path).catch(() => null);
            if (held && held.length > 20_000) return;
            await sleep(10);
        }
        assert.fail(`nothing was written into ${path}`);
    };
    try {
        await withServer(async (server) => {
            // far below what is heard, and no wave to hear
            await new SynthDef("low", out(0, dc(0.001))).send(server);
            await new SynthDef("lower", out(0, dc(0.0005))).send(server);
            const path = join(dir, "take.wav");
            assert.equal(await server.prepareForRecord({ path }), path);
            // one before the recorder and one after, both made later than it
            new Synth("low", undefined, { action: AddAction.HEAD, server });
            new Synth("lower", undefined, { server });
            await server.sync();
            await assert.rejects(readFile(path), /ENOENT/, "prepared, it writes nothing");
            assert.equal(await server.record(), path);
            await assert.rejects(server.record({ path: "other.wav" }), /already recording/);
            await filled(path);
            assert.equal(await server.stopRecording(), path);
            const file = await readFile(path);
            const channels = file.readUInt16LE(file.indexOf("fmt ") + 10);
            assert.equal(channels, server.sizing.channels);
            assert.ok(Math.abs(file.readFloatLE(file.length - 4 * channels) - 0.0015) < 1e-6);
            assert.equal(await server.stopRecording(), null);

            // what frees every synth ends it too
            const one = join(dir, "one.wav");
            await server.record({ path: one, channels: 1 });
            await filled(one);
            server.freeAll();
            assert.equal(await server.stopRecording(), one);

            // prepared and never begun, it leaves no file
            await server.prepareForRecord({ path: join(dir, "none.wav") });
            assert.equal(await server.stopRecording(), null);
            await assert.rejects(readFile(join(dir, "none.wav")), /ENOENT/);
        });
    } finally {
        await rm(dir, { recursive: true, force: true });
    }
});
