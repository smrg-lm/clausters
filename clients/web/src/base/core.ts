// The shared core's wasm module: one load, one latch.
//
// Everything the client borrows from `clausters-core` -- the OSC codec
// (`base/osc.ts`), the id registry the allocators are built on, and the clock
// arithmetic a later milestone adds -- comes out of the same wasm instance, so
// the load belongs here rather than in whichever module happens to need it
// first. `await loadCore()` is idempotent; in a browser every core-backed
// call needs one prior await, since the module has to be fetched. Under node
// the file is at hand, so the first call that needs the core reads it off
// disk at once (`requireCore`) and the await is only what a page also writes.
//
// In the browser the default locates the `.wasm` next to the glue. Under node
// the same call reads it off disk instead (node's `fetch` does not open a
// `file://` URL), which is what makes the client a **node target** and not
// only a page's: a script gets the core by awaiting `loadCore()`, the way a
// page does. Passing the bytes explicitly still works and is what a caller
// with its own copy -- a bundler's asset, a test -- does.

import initCore, {
    initSync,
    IdSpaces,
    MpeAssigner,
    Registry,
    shareOf as coreShareOf,
    WidgetIds,
    graph_bus_reserved,
    midiWriteClip,
    midiWriteClipUmp,
    midiReadClip,
    midiReadSmf,
    midiWriteSmf,
    midiWriteSmfTempo,
    mpeExpressionMessages,
    mpeZoneMessages,
    node_id_partition,
} from "../core/clausters_core_web.js";

export { IdSpaces, Registry, WidgetIds, coreShareOf };

// The MIDI file writers (`clausters-midi`, through the core's door). Straight
// re-exports: they take and return flat bytes, so there is nothing to convert
// at the boundary -- and a page writing a `.mid` writes the same bytes the
// Python client does, which is the whole reason they are not a TS function.
export { midiReadClip, midiReadSmf, midiWriteClip, midiWriteClipUmp, midiWriteSmf, midiWriteSmfTempo };

// The outgoing half of MPE, from the same crate: which member channel a note
// of a zone goes on, and the bytes a zone and a note's expression are written
// as. The rule is the crate's so that a zone played from a page and from the
// Python client is the same messages on the same channels.
export { MpeAssigner, mpeExpressionMessages, mpeZoneMessages };

let loaded: Promise<void> | null = null;
let ready = false;

/**
 * Whether the core wasm is in memory -- `false` until a {@link loadCore} has
 * resolved.
 */
export function coreLoaded(): boolean {
    return ready;
}

/**
 * Throws unless the core is loaded, naming what was being called.
 *
 * The reason this exists rather than letting the call fall through: the
 * generated glue reads an uninitialised binding, so an unloaded core surfaces
 * as `Cannot read properties of undefined (reading 'rng_new')`, and a call at
 * a module's top level takes the whole module down with **no message at all**
 * -- a page that renders nothing and logs nothing. That failure shipped a
 * broken example once; this is what it says instead.
 */
export function requireCore(what: string): void {
    if (ready || loadHereNow()) return;
    throw new Error(
        `clausters: ${what} is computed by the shared core, which is not `
        + "loaded yet -- `await loadCore()` before the first call. (The core "
        + "is wasm here and has to be fetched; the Python client's is "
        + "already in the process, which is why a script has no such line.)",
    );
}

/**
 * **Under node, the core read off disk at once**: what lets the first call
 * that needs it go without an `await loadCore()`, as a pure function such as
 * a reply's reader is called. `false` where it cannot be -- in a browser,
 * which has to fetch the module, and on a node too old to hand its file
 * system over synchronously.
 */
function loadHereNow(): boolean {
    const proc = (globalThis as {
        process?: { getBuiltinModule?: (name: string) => unknown };
    }).process;
    const fs = underNode()
        ? (proc?.getBuiltinModule?.("node:fs") as
              | { readFileSync(url: URL): Uint8Array }
              | undefined)
        : undefined;
    if (!fs) return false;
    for (const url of wasmOnDisk()) {
        try {
            initSync({ module: fs.readFileSync(url) });
        } catch (error) {
            if ((error as { code?: string }).code === "ENOENT") continue;
            throw error;
        }
        ready = true;
        loaded ??= Promise.resolve();
        return true;
    }
    return false;
}

/**
 * Loads the core wasm once (later calls reuse it). `source` overrides the
 * lookup with raw module bytes, for a caller that already holds them.
 *
 * With no argument the module is found where the environment keeps it: next to
 * the glue in a browser, and on disk under node.
 */
export function loadCore(source?: BufferSource): Promise<void> {
    loaded ??= (source === undefined ? initHere() : initCore({ module_or_path: source })).then(
        () => {
            ready = true;
        },
    );
    return loaded;
}

/** Whether this is node rather than a browser (a real `process.versions.node`). */
function underNode(): boolean {
    const proc = (globalThis as { process?: { versions?: { node?: string } } }).process;
    return typeof proc?.versions?.node === "string";
}

/**
 * The wasm as this environment holds it: the glue's own URL-relative fetch in
 * a browser, the file itself under node.
 *
 * The two candidate paths are the two layouts a node script imports this
 * module through -- the emitted package (`dist/base/core.js`, the wasm beside
 * it under `dist/core/`) and the sources it was emitted from
 * (`src/base/core.ts`, where the wasm is still only in `dist/`, since
 * `build.sh` stages the glue into `src/` and not the module). Neither is a
 * guess about an install: both are this package, read from where its own build
 * puts things.
 */
async function initHere(): Promise<unknown> {
    if (!underNode()) return initCore();
    const { readFile } = await import("node:fs/promises");
    const candidates = wasmOnDisk();
    for (const url of candidates) {
        try {
            return await initCore({ module_or_path: await readFile(url) });
        } catch (error) {
            if ((error as { code?: string }).code !== "ENOENT") throw error;
        }
    }
    throw new Error(
        "loadCore: the core wasm is not staged -- run clients/web/build.sh " +
            `(looked in ${candidates.map((u) => u.pathname).join(", ")})`,
    );
}

/** Where the wasm is on disk under node, in the order it is looked for. */
function wasmOnDisk(): URL[] {
    return [
        new URL("../core/clausters_core_web_bg.wasm", import.meta.url),
        new URL("../../dist/core/clausters_core_web_bg.wasm", import.meta.url),
    ];
}

/**
 * The boot-derived partition of the node-id space, scaled from the engine's
 * node-table capacity -- the same formula the server applies, so a client's
 * registry and the server's table agree by construction.
 */
export interface NodeIdPartition {
    /** First id a client's registry hands out. */
    clientBase: number;
    /** Client id-space size (node-table capacity with in-flight margin). */
    clientCapacity: number;
    /** First id of the server's auto range (`/synth_new -1`, GraphDef members). */
    autoBase: number;
    autoCapacity: number;
    /** First id of the server's MIDI-voice range. */
    midiBase: number;
    midiCapacity: number;
}

/**
 * The node-id partition for a node table of `maxNodes` slots. Requires a
 * prior `loadCore()`.
 */
export function nodeIdPartition(maxNodes: number): NodeIdPartition {
    return node_id_partition(maxNodes) as NodeIdPartition;
}

/**
 * The `[audio, control]` widths GraphDef instances reserve at the top of bus
 * spaces of these sizes.
 *
 * A share of what the server was configured with rather than a fixed number,
 * so ask with the counts *that* server reports: booting one with more buses
 * has to give both sides more, or raising the count would buy a multitrack not one
 * extra track. Requires a prior `loadCore()`.
 */
export function graphBusReserved(
    audioBuses: number,
    controlBuses: number,
): [number, number] {
    const [audio, control] = graph_bus_reserved(audioBuses, controlBuses);
    return [audio, control];
}

/**
 * One door of the core: a JSON request in, its answer out, an error thrown.
 * @internal
 */
export function door(call: (request: string) => string, request: unknown): Record<string, unknown> {
    const answer = JSON.parse(call(JSON.stringify(request))) as Record<string, unknown>;
    if (typeof answer.error === "string") throw new Error(answer.error);
    return answer;
}
