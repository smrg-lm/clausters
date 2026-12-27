// The programs of client_walk.py, run by the web client: the same names, in
// its own spelling. Reads the programs from argv[2] and prints a line for each
// from argv[3] on: what it gave, or the error it raised.
import { writeSync } from "node:fs";
import { readFile } from "node:fs/promises";

const src = new URL("../../../clients/web/src/", import.meta.url);
const from = (path) => import(new URL(path, src).href);
const { loadCore } = await from("base/core.ts");
await loadCore();
const { seed } = await from("base/rand.ts");
const b = await from("base/builtins.ts");
const seq = await from("seq/index.ts");
const defs = await from("defs/index.ts");
const ugens = await from("defs/ugens/index.ts");
const { SynthDef } = await from("defs/synthdef.ts");

const camel = (name) => name.replace(/_+([a-z0-9])/g, (_, c) => c.toUpperCase());
const named = (space, name) => {
    const bare = name.replaceAll("_", "").toLowerCase();
    const f = space[name] ?? space[camel(name)] ?? space[Object.keys(space).find((k) => k.toLowerCase() === bare)];
    if (typeof f !== "function") throw new ReferenceError(`no ${name}`);
    return f;
};
const special = { inf: Infinity, "-inf": -Infinity, nan: NaN };

function build(node, shared) {
    if (Array.isArray(node)) return node.map((x) => build(x, shared));
    if (node === null || typeof node !== "object") return node;
    if ("n" in node) return special[node.n];
    if ("ref" in node) return shared[node.ref];
    const args = node.a.map((x) => build(x, shared));
    if ("b" in node) return named(b, node.b)(...args);
    if ("p" in node) return named(seq, node.p)(...args);
    if ("u" in node) return named({ ...defs, ...ugens }, node.u)(...args);
    if ("m" in node) return args[0][camel(node.m)](...args.slice(1));
    throw new Error("what is this");
}

const plain = (v) => {
    if (typeof v === "number") return Number.isFinite(v) ? v : String(v).replace("Infinity", "inf").toLowerCase();
    if (typeof v === "boolean") return Number(v);
    if (Array.isArray(v)) return v.map(plain);
    if (v instanceof seq.Pattern) return "a pattern";
    if (v instanceof seq.Event) return "an event";
    if (v instanceof Map) return plain(Object.fromEntries(v));
    if (v && typeof v === "object") return Object.fromEntries(Object.entries(v).filter(([, x]) => x !== undefined).map(([k, x]) => [k, plain(x)]));
    return v ?? null;
};

// written at once: a program that never ends must not hold back the ones before
const out = { push: (line) => writeSync(1, `${JSON.stringify(line)}\n`) };
for (const program of JSON.parse(await readFile(process.argv[2], "utf8")).slice(Number(process.argv[3]))) {
    try {
        if (program.kind === "pattern") {
            seed(program.seed);
            const got = [];
            for (const x of build(program.body, [])) {
                got.push(plain(x));
                if (got.length === program.take) break;
            }
            out.push({ ok: got });
        } else {
            const shared = [];
            for (const x of program.body) shared.push(build(x, shared));
            out.push({ ok: plain(JSON.parse(JSON.stringify(new SynthDef("d", ...program.outs.map((i) => shared[i])).spec()))) });
        }
    } catch (e) {
        out.push({ error: `${e.name}: ${e.message}`.slice(0, 200) });
    }
}
