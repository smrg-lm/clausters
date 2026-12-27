// The def model against the Python client's, on the shared vectors.
//
// `gen-def-vectors.py` freezes the spec JSON the Python builders emit for a
// set of graphs; each case here rebuilds the same graph with the TS builders
// and asserts the emitted spec is identical. The two surfaces are written
// independently (TypeScript composes by method where Python composes by
// operator) -- what has to match is only the wire, which is the whole point of
// the shared def format.
//
// Needs the core wasm staged (`./build.sh`); run with `npm test`.

import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import * as B from "../src/base/builtins.ts";
import { loadCore } from "../src/base/core.ts";
import { FaustDef } from "../src/defs/faustdef.ts";
import { GraphDef } from "../src/defs/graphdef.ts";
import { SynthDef } from "../src/defs/synthdef.ts";
import * as box from "../src/defs/boxes.ts";
import * as sig from "../src/defs/signals.ts";
import {
    DoneAction,
    Env,
    chans,
    control,
    conv,
    dbrown,
    dbufrd,
    demand,
    dgeom,
    dibrown,
    diskIn,
    diskOut,
    diwhite,
    drand,
    dseq,
    dseries,
    dshuf,
    dstutter,
    dswitch1,
    dup,
    duty,
    dwhite,
    dxrand,
    envGen,
    fft,
    ifft,
    impulse,
    lpf,
    madd,
    midSide,
    mix,
    out,
    outCtl,
    pan2,
    panAz,
    partconvFrames,
    pvAdd,
    pvBinShift,
    pvBrickWall,
    pvCopyPhase,
    pvKernel,
    pvMagAbove,
    pvMagBelow,
    pvMagClip,
    pvMagFreeze,
    pvMagMul,
    pvMagShift,
    pvMagSmear,
    pvMax,
    pvMin,
    pvMul,
    replaceOut,
    rotate2,
    saw,
    sendTrig,
    sine,
    stereoWidth,
    svf,
    svfMorph,
    tduty,
    whiteNoise,
} from "../src/defs/ugens/index.ts";
import type { Channel } from "../src/defs/ugens/index.ts";
import * as U from "../src/defs/ugens/index.ts";
import {
    binIndex,
    binfreq,
    mag,
    nbins,
    param,
    phase,
    pvOp,
} from "../src/defs/pv_expr.ts";

const here = new URL(".", import.meta.url);

await loadCore();

interface Vectors {
    synthdefs: { name: string; spec: unknown }[];
    faustdefs: { name: string; payload: unknown }[];
    graphdefs: { name: string; spec: unknown }[];
    scalars: { name: string; args: number[]; value: number }[];
}

const vectors: Vectors = JSON.parse(
    await readFile(new URL("def-vectors.json", here), "utf8"),
) as Vectors;

const find = <T extends { name: string }>(rows: T[], name: string): T => {
    const row = rows.find((r) => r.name === name);
    assert.ok(row, `no vector named '${name}' -- regenerate def-vectors.json`);
    return row;
};

/** The TS side of each named vector, built independently of the Python one. */
const synthdefs: Record<string, () => SynthDef> = {
    beep: () => new SynthDef("beep", out(0.0, sine(440.0))),

    controls_stereo: () => {
        const freq = control("freq", 440.0);
        const amp = control("amp", 0.2);
        return new SynthDef("controls_stereo", out(0.0, dup(sine(freq).mul(amp))));
    },

    // A channel list on a bus that is a control, for all three writers.
    stereo_on_control: () => {
        const bus = control("out", 0.0);
        const pair = dup(sine(440.0));
        return new SynthDef(
            "stereo_on_control",
            out(bus, pair),
            replaceOut(bus, pair),
            outCtl(bus, pair),
        );
    },

    // A control reused in two places serializes once and is referenced twice.
    shared_control: () => {
        const shared = control("freq", 200.0);
        return new SynthDef(
            "shared",
            out(0.0, sine(shared).mul(sine(shared.mul(2.0)))),
        );
    },

    range_maps: () => {
        const lfo = sine(0.2).atRate("kr");
        return new SynthDef(
            "maps",
            out(
                0.0,
                sine(lfo.linexp(-1.0, 1.0, 200.0, 8000.0))
                    .mul(sine(0.7).lincurve(-1.0, 1.0, 0.0, 0.5, -4.0, "none"))
                    .mul(sine(3.0).linlin(-1.0, 1.0, 0.0, sine(0.1))),
            ),
        );
    },

    two_bounds: () =>
        new SynthDef(
            "bounds",
            out(
                0.0,
                sine(0.3)
                    .fold(-0.5, 0.5)
                    .mul(sine(2.0).wrap(0.0, sine(0.1)).hanwindow())
                    .mul(sine(5.0).clip(-0.25, 0.75).scaleneg(0.5).roundup(0.125)),
            ),
        ),

    random_draws: () =>
        new SynthDef(
            "draws",
            out(
                0.0,
                sine(sine(3.0).abs().exprand(800.0))
                    .mul(sine(0.2).abs().coin())
                    .mul(sine(1.0).rand2())
                    .mul(sine(2.0).rrand(0.25)),
            ),
        ),

    typed_controls_env: () => {
        const gate = control("gate", 1.0, { rate: "tr" });
        const cutoff = control("cutoff", 800.0, { lag: 0.1, lagDown: 0.5 });
        const env = Env.adsr(0.01, 0.2, 0.6, 0.4);
        return new SynthDef(
            "voice",
            out(
                0.0,
                lpf(saw(110.0), cutoff).mul(
                    envGen(env, { gate, doneAction: DoneAction.FREE_SELF }),
                ),
            ),
        );
    },

    generic_ops: () =>
        new SynthDef("ops", out(0.0, sine(440.0).distort().max(0.1))),

    mix_fold: () => {
        const voices: Channel[] = Array.from({ length: 7 }, (_u, n) =>
            sine(110.0 * (n + 1)));
        return new SynthDef("fold", out(0.0, madd(mix(voices), 0.1, 0.0)));
    },

    pan: () => new SynthDef("pan", out(0.0, pan2(whiteNoise(), 0.3))),

    side_effect_only: () =>
        new SynthDef("watch", sendTrig(sine(1.0), 7, 0.5)),

    rates_and_chans: () =>
        new SynthDef(
            "rates",
            out(0.0, chans(sine(5.0).atRate("kr"), sine(7.0).atRate("kr"))),
        ),

    // ---- the full catalogue: one case per family the port filled out ----

    // Every demand *source*, nested the way the family is meant to be: a
    // sequence whose items are themselves streams. The `dr` rate rides along.
    demand_sources: () => {
        const steps = dseq([
            dseries(3, 60.0, 2.0),
            dgeom(2, 220.0, 1.5),
            dwhite(1, 100.0, 200.0),
            diwhite(1, 48.0, 72.0),
            dbrown(1, 0.0, 1.0, 0.1),
            dibrown(1, 0, 12, 1),
        ], 2.0);
        return new SynthDef(
            "sources",
            out(0.0, sine(demand(impulse(8.0), 0.0, steps))),
        );
    },

    // The pickers, the stutter, the buffer read and both drivers.
    demand_drivers: () => {
        const picked = dswitch1(
            dxrand([0.0, 1.0, 2.0], 0.0),
            dshuf([110.0, 220.0, 330.0], 1.0),
            dstutter(2.0, drand([440.0, 550.0])),
            dbufrd(control("buf", 0.0, { rate: "ir" }), dseries(0, 0.0, 1.0)),
        );
        return new SynthDef(
            "drivers",
            out(
                0.0,
                sine(duty(dseq([0.25, 0.5], 0.0), 0.0, picked, DoneAction.NONE))
                    .mul(tduty(0.5, 0.0, 0.2, DoneAction.NONE, 1.0)),
            ),
        );
    },

    // The frequency-domain chain: `fft` carries the static fields, every
    // `pv*` transforms in place, `ifft` closes it. Two chains, so the
    // combiners have a B side.
    spectral_chain: () => {
        const opts = { fftSize: 512, hop: 0.25, wintype: 1 };
        let a = fft(whiteNoise(), 1.0, opts);
        let b = fft(saw(110.0), 1.0, opts);
        a = pvMagAbove(a, 3.0);
        a = pvMagBelow(a, 200.0);
        a = pvMagClip(a, 50.0);
        a = pvBrickWall(a, 0.4);
        a = pvMagSmear(a, 2.0);
        a = pvMagFreeze(a, control("freeze", 0.0));
        a = pvBinShift(a, 1.5, 2.0);
        a = pvMagShift(a, 0.5, -1.0);
        b = pvMul(b, pvAdd(pvMin(a, b), pvMax(a, b)));
        b = pvCopyPhase(pvMagMul(a, b), b);
        return new SynthDef("spectral", out(0.0, ifft(b)));
    },

    // A per-bin program: every term the expression language has, a unary, a
    // comparison and both expressions, so the token lists are compared whole.
    pv_kernel_expr: () => {
        const tilt = param(0).mul(
            pvOp("add", 1.0, pvOp("mul", 4.0, binIndex).div(nbins)),
        );
        return new SynthDef(
            "kernel",
            out(0.0, ifft(pvKernel(fft(whiteNoise()), {
                mag: mag.mul(mag.ge(tilt)).mul(binfreq.div(1000.0).sqrt()),
                phase: phase.add(param(1)),
                params: [control("thresh", 2.0), control("spin", 0.0)],
            }))),
        );
    },

    // Partitioned convolution, whose two static fields size the instance.
    convolution: () =>
        new SynthDef(
            "conv",
            out(0.0, conv(saw(110.0), control("kernel", 0.0, { rate: "ir" }), {
                fftSize: 512,
                partitions: 8,
            })),
        ),

    // The stereo field: the three matrices, each building one UGen per
    // channel with the index as its last input.
    stereo_field: () => {
        const ms = midSide(sine(220.0), saw(110.0));
        const turned = rotate2(ms.at(0), ms.at(1), 0.25);
        return new SynthDef(
            "field",
            out(0.0, stereoWidth(turned.at(0), turned.at(1), 1.5)),
        );
    },

    ring_pan: () =>
        new SynthDef(
            "ring",
            out(0.0, panAz(4, whiteNoise(), 0.3, 0.5, 3.0, 0.0)),
        ),

    // The state-variable filter, once with the tap gains given directly and
    // once swept by `svfMorph` -- with a signal position, whose clamps are
    // graph nodes, and with a constant one, whose clamps fold to numbers.
    svf_taps: () =>
        new SynthDef(
            "taps",
            out(0.0, svf(saw(110.0), 800.0, { rq: 0.3 }, 1.0, -0.5, 1.0)),
        ),

    svf_sweep: () => {
        const pos = control("morph", 0.0);
        return new SynthDef(
            "sweep",
            out(
                0.0,
                svf(saw(110.0), 800.0, { rq: 0.3 }, ...svfMorph(pos))
                    .add(svf(saw(55.0), 400.0, { rq: 0.3 }, ...svfMorph(0.5))),
            ),
        );
    },

    // Streaming disk I/O: static fields beside the one input, and a def whose root is the
    // recorder's pass-through.
    disk_io: () =>
        new SynthDef(
            "disk",
            out(0.0, diskOut(
                diskIn(0.0, { path: "/tmp/loop.wav", loop: true, start: 480 }).mul(0.5),
                { path: "/tmp/take.wav", format: "float" },
            )),
        ),
};

for (const [name, build] of Object.entries(synthdefs)) {
    test(`SynthDef parity: ${name}`, () => {
        const expected = find(vectors.synthdefs, name).spec;
        assert.deepEqual(build().spec(), expected);
    });
}

// The Faust signal tree: one tone def, and the same tone as two outputs.
function faustTone(): sig.Signal {
    const freq = sig.hslider("freq", 440.0, 20.0, 2000.0, 0.01);
    const amp = sig.hslider("amp", 0.2, 0.0, 1.0, 0.001);
    // A phasor by explicit feedback: the running sum of freq/sr, wrapped.
    const step = () => freq.div(sig.sr());
    const phasor = sig.rec((s) => {
        const next = s.add(step());
        return next.sub(next.floor());
    });
    return sig.sin(phasor.mul(2.0 * sig.PI)).mul(amp);
}

test("FaustDef parity: a signal-tree tone", () => {
    const expected = find(vectors.faustdefs, "faust_tone").payload;
    const def = FaustDef.fromSignals("tone", faustTone());
    assert.deepEqual(JSON.parse(def.dumpDef()), expected);
    assert.deepEqual(def.controlNames(), ["freq", "amp"]);
});

test("FaustDef parity: two outputs", () => {
    const expected = find(vectors.faustdefs, "faust_stereo").payload;
    const tone = faustTone();
    const def = FaustDef.fromSignals("stereo", tone, tone.mul(0.5));
    assert.deepEqual(JSON.parse(def.dumpDef()), expected);
});

// The box algebra's three vectors. Written against the TS surface only -- the
// application is `.call(...)` where Python calls the box itself and `.outs()` is
// the same enumeration -- so what is compared is the emitted tree, never the
// spelling that built it.

test("FaustDef parity: a box tree of library fragments", () => {
    const expected = find(vectors.faustdefs, "box_voice").payload;
    const freq = box.hslider("freq", 220.0, 20.0, 2000.0, 0.1);
    const cutoff = box.hslider("cutoff", 900.0, 50.0, 8000.0, 1.0);
    const amp = box.hslider("amp", 0.2, 0.0, 1.0, 0.001);
    const tone = box.faust("os.osc", { ins: 1, outs: 1 }).call(freq).mul(amp);
    const dry = box.faust("fi.lowpass", 3, { ins: 2, outs: 1 }).call(cutoff, tone);
    const wet = box.faust("re.stereo_freeverb", 0.80, 0.70, 0.55, 23, { ins: 2, outs: 2 })
        .call(dry, dry);
    const [left, right] = wet.outs();
    const voice = box.par(
        dry.mul(0.5).add(left.mul(0.15)),
        dry.mul(0.5).add(right.mul(0.15)),
    );
    const def = FaustDef.fromBox("voice", voice);
    assert.deepEqual(JSON.parse(def.dumpDef()), expected);
    assert.deepEqual(def.controlNames(), ["cutoff", "freq", "amp"]);
});

test("FaustDef parity: the algebra over wires", () => {
    const expected = find(vectors.faustdefs, "box_algebra").payload;
    const algebra = box.hgroup("bits", box.seq(
        box.par(box.wire(), box.cut()),
        box.split(box.wire(), box.par(box.wire(), box.wire())),
        box.par(box.delay1(box.wire()), box.wire()),
        box.merge(box.par(box.wire(), box.wire()), box.wire()),
    ));
    assert.deepEqual(JSON.parse(FaustDef.fromBox("algebra", algebra).dumpDef()), expected);
    assert.equal(algebra.numInputs, 2);
    assert.equal(algebra.numOutputs, 1);
});

test("FaustDef parity: a table read, gated and scaled", () => {
    const expected = find(vectors.faustdefs, "box_table").payload;
    const tbl = box.rdtable(box.waveform([0.0, 0.5, 1.0, 0.5]), box.rint(box.wire()));
    const gated = box.select2(box.checkbox("mute"), tbl, 0.0);
    const fade = box.hslider("gain", 0.5, 0.0, 1.0, 0.001).rsub(1.0);
    const table = box.vgroup("read", gated.mul(fade.div(box.sr())));
    assert.deepEqual(JSON.parse(FaustDef.fromBox("table", table).dumpDef()), expected);
});

test("a box tree that reuses one wire object is rejected", () => {
    const w = box.wire();
    assert.throws(() => FaustDef.fromBox("reused", box.par(w, w)), /each wire/);
    // Any other value may be shared: the server computes the subtree once.
    const shared = box.hslider("freq", 220.0, 20.0, 2000.0, 0.1);
    assert.ok(FaustDef.fromBox("shared", box.par(shared, shared)));
});

test("a box's arity is what the composition rules make it", () => {
    assert.equal(box.wire().numInputs, 1);
    assert.equal(box.cut().numOutputs, 0);
    // An unapplied fragment declares nothing, and says so rather than guessing.
    const opaque = box.faust("os.osc");
    assert.equal(opaque.numOutputs, null);
    assert.throws(() => opaque.outs(), /arity is unknown/);
    // `a ~ b` eats b's outputs off a's inputs.
    const loop = box.rec(
        box.faust("+", { ins: 2, outs: 1 }),
        box.faust("*(0.99)", { ins: 1, outs: 1 }),
    );
    assert.equal(loop.numInputs, 1);
    assert.equal(loop.numOutputs, 1);
    // Selecting the only channel of a one-output box is the box itself.
    const one = box.faust("os.osc", { ins: 1, outs: 1 });
    assert.equal(one.get(0), one);
});

test("GraphDef parity: a wired chain with a scaled port", () => {
    const expected = find(vectors.graphdefs, "graph_chain").spec;
    const g = new GraphDef("chain");
    const bus = g.bus("mix");
    const src = g.add("gsrc", { out: bus, level: 1.0 });
    g.add("gsink", { in: bus, out: "OUT" });
    g.add("gvoice", { out: bus }, { voice: true });
    g.port("gain", [src.control("level").scaled(2.0, 0.1)], 0.5);
    assert.deepEqual(g.spec(), expected);
});

test("GraphDef parity: a nested graph in a slot, with its port re-exported", () => {
    const expected = find(vectors.graphdefs, "graph_host").spec;
    const h = new GraphDef("host");
    const mix = h.bus("mix");
    h.bus("out", { external: true });
    h.add("gsink", { in: mix, out: "OUT" });
    const part = h.add("sub", { out: mix }, { kind: "graph", slot: "parts" });
    h.port("part/gain", [part.control("gain").scaled(2.0)], 0.5);
    assert.deepEqual(h.spec(), expected);
});

// The catalogue's one plain-number helper: it sizes a buffer rather than
// building a graph, so it is frozen as values.
test("scalar parity: partconvFrames", () => {
    for (const row of vectors.scalars.filter((r) => r.name === "partconv_frames")) {
        const [irFrames, fftSize] = row.args as [number, number];
        assert.equal(partconvFrames(irFrames, fftSize), row.value,
            `partconvFrames(${String(irFrames)}, ${String(fftSize)})`);
    }
});

// ---- the rules the spec walk enforces, which no vector can show ----

test("a def needs at least one root", () => {
    assert.throws(() => new SynthDef("empty"), TypeError);
});

test("a channel list cannot feed a single-channel input", () => {
    const stereo = dup(sine(440.0));
    assert.throws(
        () => new SynthDef("bad", out(0.0, lpf(stereo as never, 800.0))).spec(),
        TypeError,
    );
});

test("a multichannel writer takes one bus, not a list of them", () => {
    const stereo = dup(sine(440.0));
    assert.throws(() => out([0.0, 2.0] as never, stereo), TypeError);
});

test("one control name cannot carry two definitions", () => {
    const a = control("freq", 440.0);
    const b = control("freq", 220.0);
    assert.throws(
        () => new SynthDef("clash", out(0.0, sine(a).mul(sine(b)))).spec(),
        TypeError,
    );
});

test("a modulated delaytime must state how long the line is", async () => {
    const { delayL } = await import("../src/defs/ugens/index.ts");
    assert.throws(() => delayL(sine(440.0), sine(1.0)), TypeError);
    // With the size stated it builds, and the size rides as a static field.
    const spec = new SynthDef(
        "echo",
        out(0.0, delayL(sine(440.0), sine(1.0).mul(0.1), 0.5)),
    ).spec();
    const line = spec.ugens.find((u) => u.kind === "DelayL");
    assert.equal(line?.max_delay, 0.5);
});

test("a list where one signal goes never reaches the wire as null", () => {
    const pair = () => [U.saw(200), U.saw(300)];
    const builders = Object.entries(U as Record<string, unknown>).filter(
        (entry): entry is [string, (...args: unknown[]) => unknown] =>
            typeof entry[1] === "function" && /^[a-z]/.test(entry[0]),
    );
    let refused = 0;
    for (const [name, build] of builders) {
        for (let at = 0; at < 8; at++) {
            const args: unknown[] = Array.from({ length: at }, () => 1);
            let text = "";
            try {
                const built = build(...args, pair());
                if (!(built instanceof U.Ugen)) continue;
                text = new SynthDef("listed", built).dumpDef();
            } catch (error) {
                assert.ok(error instanceof Error, `${name} at ${at}`);
                refused += 1;
                continue;
            }
            assert.ok(!text.includes("null"), `${name} at ${at}: ${text}`);
        }
    }
    assert.ok(refused > 100, `${refused} refused`);
    assert.throws(() => U.svfMorph(pair() as never), TypeError);
    assert.throws(() => U.sine(Number.NaN), /input 0 of Sine is NaN/);
    assert.throws(() => U.sine(Number.POSITIVE_INFINITY), /a constant is a finite number/);
});

test("an operator between two constants is the core's builtin", () => {
    assert.deepEqual([...U.dup(0.5).clip2(0.25)], [0.25, 0.25]);
    assert.deepEqual([...U.dup(69).midicps()], [440, 440]);
});

test("lufs and sendPeakRms take no signals, as the reference client's do", () => {
    assert.deepEqual(U.lufs().inputs, [0, 0, 1]);
    assert.deepEqual(U.sendPeakRms().inputs, [20, 3, -1]);
});

test("an empty list gives an empty list, whatever it is widened to", () => {
    for (const answer of [
        B.sqrt([]), B.clip2([], 2), B.clip2(2, []), B.clip2([], [1]), B.clip([], 0, 1),
        B.clip(1, [], [2]), B.linlin([], 0, 1, 0, 2), B.blend([], [1, 2], 0.5),
    ]) {
        assert.deepEqual(answer, []);
    }
});
