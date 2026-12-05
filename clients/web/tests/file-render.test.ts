// An offline render written to its file a run at a time, reading the files
// its score reads the moment it needs them (`src/engine/file-render.ts`).
//
// Under node the files are the disk, read and written through `fs`; in a page
// they are the page's storage, through sync access handles in a Worker of the
// render's own (`tests/disk.html`). The render is the engine's either way, so
// what is checked here is what both places get:
//
//  - a render to a file is the render in memory, sample for sample;
//  - a file streamed by `DiskIn` in a render is read from its first frame --
//    a stream reads inside the block that needs it, as a native render's
//    waits for its thread, so nothing is played as silence;
//  - a file that is not a WAV is streamed through the decoder, from its top,
//    as a native render streams a compressed one.

import assert from "node:assert/strict";
import { mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { loadCore } from "../src/base/core.ts";
import { OscNrtInterface } from "../src/base/connection.ts";
import type { OscArg } from "../src/base/osc.ts";
import { SynthDef } from "../src/defs/synthdef.ts";
import { diskIn, diskOut, out, sine } from "../src/defs/ugens/index.ts";
import { decodeSoundfile } from "../src/engine/codec.ts";
import { loadRenderer } from "../src/engine/render.ts";
import { _renderScore } from "../src/render.ts";
import { runSteps } from "../src/steps.ts";
import { StepRunner } from "../src/core/clausters_core_web.js";
import type { Server } from "../src/defs/server/index.ts";

const here = new URL(".", import.meta.url);
await loadCore();
await loadRenderer(await readFile(new URL("../dist/engine/clausters_web_bg.wasm", here)));

const RATE = 48_000;

/** A mono float WAV of `frames` samples, every one `value`. */
function constant(value: number, frames: number): Uint8Array {
    const bytes = new Uint8Array(44 + frames * 4);
    const view = new DataView(bytes.buffer);
    const ascii = (at: number, text: string) =>
        [...text].forEach((c, i) => (bytes[at + i] = c.charCodeAt(0)));
    ascii(0, "RIFF"); view.setUint32(4, 36 + frames * 4, true); ascii(8, "WAVE");
    ascii(12, "fmt "); view.setUint32(16, 16, true); view.setUint16(20, 3, true);
    view.setUint16(22, 1, true); view.setUint32(24, RATE, true);
    view.setUint32(28, RATE * 4, true); view.setUint16(32, 4, true);
    view.setUint16(34, 32, true); ascii(36, "data"); view.setUint32(40, frames * 4, true);
    for (let i = 0; i < frames; i++) view.setFloat32(44 + i * 4, value, true);
    return bytes;
}

/**
 * A mono 16-bit AIFF at 48 kHz of `frames` samples, every one `value`: a
 * file a render reads through the decoder, as it does a compressed one, since
 * only a WAV family is read by arithmetic.
 */
function aiff(value: number, frames: number): Uint8Array {
    const data = frames * 2;
    const bytes = new Uint8Array(12 + 26 + 16 + data);
    const view = new DataView(bytes.buffer);
    const ascii = (at: number, text: string) =>
        [...text].forEach((c, i) => (bytes[at + i] = c.charCodeAt(0)));
    ascii(0, "FORM"); view.setUint32(4, bytes.length - 8); ascii(8, "AIFF");
    ascii(12, "COMM"); view.setUint32(16, 18); view.setUint16(20, 1);
    view.setUint32(22, frames); view.setUint16(26, 16);
    // 48000 as an 80-bit extended float: exponent 16383 + 15, mantissa 0xBB80 << 48
    bytes.set([0x40, 0x0e, 0xbb, 0x80, 0, 0, 0, 0, 0, 0], 28);
    ascii(38, "SSND"); view.setUint32(42, 8 + data);
    for (let i = 0; i < frames; i++) view.setInt16(54 + i * 2, Math.round(value * 32768));
    return bytes;
}

const s = (v: string): OscArg => ["s", v];
const i = (v: number): OscArg => ["i", v];

test("a render to a file is the render in memory, sample for sample", async () => {
    const dir = await mkdtemp(join(tmpdir(), "clausters-file-render-"));
    try {
        const score = () => {
            const nrt = new OscNrtInterface();
            const def = new SynthDef("tone", out(0, sine(660).mul(0.5)));
            nrt.addBundle(0, [
                { addr: "/def_send", args: [s("synth"), s(def.dumpDef())] },
                { addr: "/synth_new", args: [s("tone"), i(1000), i(0), i(1)] },
            ]);
            nrt.addBundle(0.75, [{ addr: "/node_free", args: [i(1000)] }]);
            return nrt.score.bytes();
        };
        const path = join(dir, "tone.w64");
        const inMemory = await _renderScore(score(), { sampleRate: RATE, channels: 1, seed: 7 });
        const written = await _renderScore(score(), { sampleRate: RATE, channels: 1, seed: 7, path });
        assert.equal(written.samples, null);
        assert.equal(written.frames, inMemory.frames);
        const back = await decodeSoundfile(await readFile(path), path, 0, -1);
        assert.equal(back.frames, inMemory.frames);
        assert.deepEqual([...back.samples], [...inMemory.samples!]);
        assert.deepEqual(written.peak, inMemory.peak);
    } finally {
        await rm(dir, { recursive: true, force: true });
    }
});

test("a render that fails leaves the file it was to replace", async () => {
    const dir = await mkdtemp(join(tmpdir(), "clausters-file-render-"));
    try {
        const path = join(dir, "take.wav");
        await writeFile(path, constant(0.25, 4_800));
        const was = await readFile(path);
        const score = (input: string) => {
            const def = new SynthDef("over", out(0, diskIn(1, { path: input }).mul(2)));
            const nrt = new OscNrtInterface();
            nrt.addBundle(0, [
                { addr: "/def_send", args: [s("synth"), s(def.dumpDef())] },
                { addr: "/synth_new", args: [s("over"), i(1000), i(0), i(0)] },
            ]);
            nrt.addBundle(0.1, [{ addr: "/node_free", args: [i(1000)] }]);
            return nrt.score.bytes();
        };
        await assert.rejects(
            _renderScore(score(join(dir, "missing.wav")), { sampleRate: RATE, channels: 1, path }),
        );
        assert.deepEqual(await readFile(path), was);
        assert.deepEqual(await readdir(dir), ["take.wav"], "and nothing beside it");
        // and a render may read the file it replaces
        await _renderScore(score(path), { sampleRate: RATE, channels: 1, path });
        const back = await decodeSoundfile(await readFile(path), path, 0, -1);
        assert.ok(back.frames >= 4_800 && [...back.samples].slice(0, 4_800).every((v) => v === 0.5));
        assert.deepEqual(await readdir(dir), ["take.wav"]);
    } finally {
        await rm(dir, { recursive: true, force: true });
    }
});

test("a file a render streams is read from its first frame", async () => {
    const dir = await mkdtemp(join(tmpdir(), "clausters-file-render-"));
    try {
        const a = join(dir, "a.wav");
        await writeFile(a, constant(0.25, 48_000));
        const def = new SynthDef("stream", out(0, diskIn(1, { path: a })));
        const nrt = new OscNrtInterface();
        nrt.addBundle(0, [
            { addr: "/def_send", args: [s("synth"), s(def.dumpDef())] },
            { addr: "/synth_new", args: [s("stream"), i(1000), i(0), i(0)] },
        ]);
        nrt.addBundle(0.5, [{ addr: "/node_free", args: [i(1000)] }]);
        const path = join(dir, "out.wav");
        const stats = await _renderScore(nrt.score.bytes(), { sampleRate: RATE, channels: 1, path });
        assert.equal(stats.frames, 24_000);
        const back = await decodeSoundfile(await readFile(path), path, 0, -1);
        const samples = [...back.samples];
        assert.equal(samples[0], 0.25, "the first frame is the file's, not silence");
        assert.ok(samples.every((v) => v === 0.25), "the file throughout");
    } finally {
        await rm(dir, { recursive: true, force: true });
    }
});

test("a file a render streams is decoded when it is not a WAV", async () => {
    const dir = await mkdtemp(join(tmpdir(), "clausters-file-render-"));
    try {
        const a = join(dir, "a.aiff");
        await writeFile(a, aiff(0.25, 48_000));
        const def = new SynthDef("stream", out(0, diskIn(1, { path: a })));
        const nrt = new OscNrtInterface();
        nrt.addBundle(0, [
            { addr: "/def_send", args: [s("synth"), s(def.dumpDef())] },
            { addr: "/synth_new", args: [s("stream"), i(1000), i(0), i(0)] },
        ]);
        nrt.addBundle(0.5, [{ addr: "/node_free", args: [i(1000)] }]);
        const path = join(dir, "out.wav");
        const stats = await _renderScore(nrt.score.bytes(), { sampleRate: RATE, channels: 1, path });
        assert.equal(stats.frames, 24_000);
        const back = await decodeSoundfile(await readFile(path), path, 0, -1);
        const samples = [...back.samples];
        assert.equal(samples[0], 0.25, "the first frame is the file's, decoded");
        assert.ok(samples.every((v) => v === 0.25), "the file throughout");
    } finally {
        await rm(dir, { recursive: true, force: true });
    }
});

test("a step that works on files is refused and does nothing", async () => {
    // **Nothing hands a client a file step**: a render, a store, a
    // replacement and a copy are the application's, which holds every editor that saves or renders.
    // One that arrives is refused, naming it, before what is sent with it
    // goes out, and the storage is left as it was.
    const dir = await mkdtemp(join(tmpdir(), "clausters-file-steps-"));
    try {
        const kept = join(dir, "kept.wav");
        await writeFile(kept, "RIFF");
        const nrt = new OscNrtInterface();
        nrt.addBundle(0, [{ addr: "/status", args: [] }]);
        const score = [...nrt.score.bytes()].map((b) => b.toString(16).padStart(2, "0")).join("");
        const fileSteps: Record<string, unknown> = {
            store: { path: join(dir, "session.json"), contents: "{}" },
            render: { score, path: join(dir, "tone.w64"), rate: RATE, channels: 1, format: "float" },
            replace: { from: kept, to: join(dir, "replaced.wav"), held: join(dir, "held.wav") },
            copy: { from: kept, to: join(dir, "copied.wav") },
        };
        for (const [kind, step] of Object.entries(fileSteps)) {
            const sent: string[] = [];
            const server = { sendMsg: (addr: string) => sent.push(addr) } as unknown as Server;
            const runner = new StepRunner();
            await assert.rejects(
                runSteps(server, runner, [
                    { send: { addr: "/before", args: [] } },
                    { [kind]: step },
                    { send: { addr: "/after", args: [] } },
                ]),
                new RegExp(`a ${kind} step`),
            );
            assert.deepEqual(sent, [], kind);
            assert.deepEqual(JSON.parse(runner.call(JSON.stringify({ verb: "idle" }))), { idle: true });
        }
        const { readdir } = await import("node:fs/promises");
        assert.deepEqual(await readdir(dir), ["kept.wav"]);
    } finally {
        await rm(dir, { recursive: true, force: true });
    }
});

test("a failed walk leaves nothing for the next on its runner", async () => {
    const dir = await mkdtemp(join(tmpdir(), "clausters-failed-walk-"));
    try {
        const nrt = new OscNrtInterface();
        const def = new SynthDef("tone", out(0, sine(660).mul(0.5)));
        nrt.addBundle(0, [
            { addr: "/def_send", args: [s("synth"), s(def.dumpDef())] },
            { addr: "/synth_new", args: [s("tone"), i(1000), i(0), i(0)] },
        ]);
        nrt.addBundle(0.5, [{ addr: "/node_free", args: [i(1000)] }]);
        const score = [...nrt.score.bytes()].map((b) => b.toString(16).padStart(2, "0")).join("");
        const sent: string[] = [];
        // a server that refuses every command a step waits on
        const server = {
            sendMsg: (addr: string) => sent.push(addr),
            request: async (addr: string) => {
                sent.push(addr);
                return { addr: "/fail", args: [addr, "refused"] };
            },
        } as unknown as Server;
        const runner = new StepRunner();
        const missing = join(dir, "missing");
        const failing: unknown[][] = [
            [
                { send: { addr: "/buffer_alloc", args: [] } },
                { await: { command: "/buffer_alloc", index: null } },
            ],
            [{ store: { path: join(missing, "session.json"), contents: "{}" } }],
            [{ render: { score, path: join(missing, "x.w64"), rate: RATE, channels: 1, format: "float" } }],
        ];
        for (const walk of failing) {
            sent.length = 0;
            await assert.rejects(runSteps(server, runner, [...walk, { send: { addr: "/stale", args: [] } }]));
            await runSteps(server, runner, [{ send: { addr: "/fresh", args: [] } }]);
            assert.equal(sent.at(-1), "/fresh");
            assert.ok(!sent.includes("/stale"), `${sent}`);
            assert.deepEqual(JSON.parse(runner.call(JSON.stringify({ verb: "idle" }))), { idle: true });
        }
    } finally {
        await rm(dir, { recursive: true, force: true });
    }
});

test("a render with no path keeps no output and does its work", async () => {
    const dir = await mkdtemp(join(tmpdir(), "clausters-file-render-"));
    try {
        const written = join(dir, "tone.wav");
        const nrt = new OscNrtInterface();
        const def = new SynthDef("recorded", diskOut(sine(660), { path: written, format: "float" }));
        nrt.addBundle(0, [
            { addr: "/def_send", args: [s("synth"), s(def.dumpDef())] },
            { addr: "/synth_new", args: [s("recorded"), i(1000), i(0), i(0)] },
        ]);
        nrt.addBundle(0.5, [{ addr: "/node_free", args: [i(1000)] }]);
        const { renderFile } = await import("../src/engine/file-render.ts");
        await renderFile({ score: nrt.score.bytes(), sampleRate: RATE, channels: 1, seed: 0n, path: "", sampleFormat: "float" });
        const head = new TextDecoder().decode((await readFile(written)).subarray(0, 4));
        assert.equal(head, "RIFF");
        // what the DiskOut wrote, and no rendered file
        const { readdir } = await import("node:fs/promises");
        assert.deepEqual(await readdir(dir), ["tone.wav"]);
    } finally {
        await rm(dir, { recursive: true, force: true });
    }
});
