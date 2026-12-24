// The NRT worker: the browser's version of the thread that is neither audio
// nor interface.
//
// A native server has one for exactly this work -- reading a soundfile,
// decoding it, building the buffer -- off both the audio thread and the network
// one. The engine in a page had no such thread, so the work landed on the
// AudioWorklet, which owes a block of audio every 2.67 ms. This is that thread.
//
// It does three things and holds nothing:
//
//  - reads a file out of the page's own filesystem (OPFS, reachable only from
//    a dedicated Worker -- see `./opfs.ts`),
//  - decodes it with **our** decoder, the same one a native server runs.
//    `decodeAudioData` is right there and is the wrong answer: it is a
//    different decoder, so the same file would become different samples in a
//    tab and in a window, and a divergence in values is the kind nothing names,
//    and
//  - compiles a Faust def. This is the page's compiler thread: natively a
//    `/def_send faust` compiles on a thread of its own and answers late, and
//    that is exactly what happens here -- the module comes back to the worklet,
//    which links it into the engine's own memory.
//
// The samples go back as a **transferred** buffer, so crossing the thread
// boundary moves them rather than copying them. Installing them is the
// worklet's business and is paced there, a run at a time.

/// <reference lib="webworker" />
import {
    extensionOf,
    listDirectory,
    makeDirectory,
    readFile,
    readRange,
    removeFile,
    sizeOf,
    trimDirectory,
    writeAt,
    writeFile,
} from "./opfs.ts";
import { opfsFiles, renderToFile, type FileRenderRequest } from "./file-render.ts";
import { loadRenderer } from "./render.ts";

/** What the worklet asks for. `ticket` comes back untouched. */
interface ReadRequest {
    type: "read";
    ticket: number;
    path: string;
    fileStart: number;
    numFrames: number;
    /** `/buffer_allocReadChannel`'s selection, in order; empty is all of them. */
    channels: number[];
}

/** `DiskIn`: the shape of a file, so the engine can build a stream on it. */
interface ShapeRequest {
    type: "shape";
    ticket: number;
    path: string;
}

/** `DiskIn`: the next span of a file being streamed. */
interface SpanRequest {
    type: "span";
    ticket: number;
    path: string;
    /** First frame wanted. */
    frame: number;
    /** How many. A short answer is the end of the file. */
    frames: number;
}

/** `/def_send faust`: compile a def. The page is the engine's compiler. */
interface FaustRequest {
    type: "faust";
    ticket: number;
    /** The def's name, for the compiler's own error messages. */
    name: string;
    /** `"source"`, `"boxes"` or `"signals"` -- which format `def` is in. */
    kind: string;
    def: string;
    /**
     * Cache it by content: an ephemeral def (`tmp_...`), whose name is new
     * every time it is sent, and one the def store keeps, which is compiled
     * again each time a page opens. The server decides, the worker keeps the
     * cache.
     */
    cached?: boolean;
}

/**
 * `/buffer_write`: put a span of a buffer in the page's filesystem.
 *
 * The runs arrive one per serving turn -- the samples leave the engine's memory
 * paced, the way a long load arrives paced -- and each is written where the
 * body has reached, so only the run is held. The header is written **once**,
 * at `final`: until then the file's head is zeros and it reads as no sound
 * file at all, which is the same rule a staged load follows -- a half-written
 * file is not a shorter take, it is a wrong one. That is what separates this
 * from `record`, whose header is written again at every flush because a
 * recording has to survive the tab closing mid-take.
 */
interface WriteRequest {
    type: "write";
    ticket: number;
    path: string;
    /** `wav`, `w64` or `rf64`, as the command's header argument settled it. */
    container: string;
    samples: Float32Array;
    channels: number;
    sampleRate: number;
    format: string;
    final: boolean;
}

/** `/midi_recordStop`: a file whose bytes are made, put in one piece. */
interface PutRequest {
    type: "put";
    ticket: number;
    path: string;
    bytes: Uint8Array<ArrayBuffer>;
}

/** `DiskOut`: append a recorded run, and close the file when `final`. */
interface RecordRequest {
    type: "record";
    ticket: number;
    path: string;
    samples: Float32Array;
    channels: number;
    sampleRate: number;
    format: string;
    final: boolean;
}

/**
 * How much linear memory the compiler currently holds.
 *
 * A diagnostic, not a capability: a compiler keeps **one** lib context for as
 * long as it lives (see `contextLive`), so the terms of every def compiled
 * through it accumulate in that one arena, and how many compilers a tab has
 * been through is the other half of the same question. Both are answered from
 * here because the compiler is loaded here and reachable from nowhere else;
 * `tests/faust-arena.html` is what asks, and what it measures is written on
 * `docs/src/platform.md`.
 */
interface FaustHeapRequest {
    type: "faust-heap";
    ticket: number;
}

/**
 * **An offline render written to a file of the page's storage**, run here
 * because this is where a file is read and written synchronously
 * (`./file-render.ts`). One render per Worker: a page that renders two at
 * once starts two, which is what several offline servers are in a tab.
 */
interface RenderRequest extends FileRenderRequest {
    type: "render";
    ticket: number;
}

/**
 * What the engine's def store reads as it starts: the records of `folders`,
 * which are data folders of the page's storage, and the tables beside them.
 */
interface StoreRequest {
    type: "store";
    ticket: number;
    folders: string[];
    /** Where they are, from a data folder (`WebServer.storeFiles`). */
    kept: { folders: string[]; files: string[] };
}

/** Records of the def store to write in the page's storage, or to remove. */
interface KeepRequest {
    type: "keep";
    ticket: number;
    files: KeptFile[];
}

/** A file of a data folder: with no `text`, one that is not there any more. */
interface KeptFile {
    path: string;
    text?: string;
}

type Request =
    | StoreRequest
    | KeepRequest
    | RenderRequest
    | ReadRequest
    | ShapeRequest
    | SpanRequest
    | WriteRequest
    | PutRequest
    | RecordRequest
    | FaustRequest
    | FaustHeapRequest
    | { type: "ping" };

/** What comes back: the samples, or the message the command fails with. */
type Response =
    | {
          type: "read";
          ticket: number;
          samples: Float32Array;
          channels: number;
          frames: number;
          sampleRate: number;
      }
    | { type: "read"; ticket: number; error: string }
    | {
          type: "shape";
          ticket: number;
          channels: number;
          sampleRate: number;
          frames: number;
      }
    | { type: "shape"; ticket: number; error: string }
    | { type: "span"; ticket: number; samples: Float32Array; frames: number }
    | { type: "span"; ticket: number; error: string }
    | { type: "record"; ticket: number; error?: string }
    | { type: "store"; ticket: number; files: KeptFile[]; error?: string }
    | { type: "keep"; ticket: number; error?: string }
    | { type: "render-progress"; ticket: number; done: number; total: number }
    | { type: "render"; ticket: number; result?: unknown; error?: string }
    | { type: "write"; ticket: number; error?: string }
    | {
          type: "faust";
          ticket: number;
          /** The module's bytes, stripped and ready to instantiate. */
          bytes: ArrayBuffer;
          /** The compiler's own JSON: the struct size and every parameter's
           *  byte offset inside it. */
          json: string;
      }
    | { type: "faust"; ticket: number; error: string }
    | { type: "faust-heap"; ticket: number; bytes: number; reloads: number }
    | { type: "ready" };

// The decoder's glue is imported dynamically: this file is type-checked
// everywhere and only ever *runs* in a browser, where `../nrt/` resolves
// against the staged bundle.
type Decoder = {
    default: (module?: unknown) => Promise<unknown>;
    decodeAudio: (
        bytes: Uint8Array,
        ext: string,
        label: string,
        fileStart: number,
        numFrames: number,
        channels: Uint32Array,
    ) => {
        samples: Float32Array;
        channels: number;
        frames: number;
        sampleRate: number;
    };
    wavHeader: (
        channels: number,
        sampleRate: number,
        format: string,
        dataBytes: number,
    ) => Uint8Array;
    encodeWavFrames: (samples: Float32Array, format: string) => Uint8Array;
    soundHeader: (
        path: string,
        container: string,
        channels: number,
        sampleRate: number,
        format: string,
        dataBytes: number,
    ) => Uint8Array;
    soundShape: (
        head: Uint8Array,
        path: string,
        fileBytes: number,
    ) => {
        channels: number;
        sampleRate: number;
        bitsPerSample: number;
        float: boolean;
        dataOffset: number;
        blockAlign: number;
        frames: number;
        spanHeader(dataBytes: number): Uint8Array;
        free(): void;
    };
    stripFaustData: (module: Uint8Array) => Uint8Array;
    faustBoxFromJson: (json: string) => number;
    faustSignalsFromJson: (json: string) => Uint32Array;
};

let decoder: Promise<Decoder> | null = null;
/** The NRT bundle's own linear memory: where the JSON interpreter's C strings
 *  live, and what the Faust shim reads them out of. */
let decoderMemory: WebAssembly.Memory | null = null;

/** Loads the decoder once, on the first read -- a page that never reads a
 *  soundfile never fetches it. */
function load(): Promise<Decoder> {
    if (decoder === null) {
        decoder = (async () => {
            const mod = (await import(
                /* @vite-ignore */ new URL("../nrt/clausters_nrt_web.js", import.meta.url).href
            )) as Decoder;
            const out = (await mod.default()) as { memory: WebAssembly.Memory };
            decoderMemory = out.memory;
            return mod;
        })();
    }
    return decoder;
}

// The Faust compiler's own glue, imported the same way and for the same
// reason: a page whose bundle carries no FaustDef never fetches the several
// megabytes of it. `libfaust-wasm` is an Emscripten module with a filesystem
// of its own -- the `.data` beside it is the Faust standard library, which is
// what lets a def `import("stdfaust.lib")`.
/** What a compilation produces: the module's bytes and the JSON beside it. */
type FaustArtifact = { cfactory: number; data: Uint8Array | number[]; json: string };

/** The Emscripten module the compiler lives in. Its heap is where the one
 *  interpreter's strings and handle arrays have to be copied to. */
type FaustModule = {
    libFaustWasm: new () => FaustLib;
    _malloc: (bytes: number) => number;
    _free: (at: number) => void;
    HEAP32: Int32Array;
};

type FaustLib = {
    version: () => string;
    createDSPFactory: (
        name: string,
        code: string,
        args: string,
        internalMemory: boolean,
    ) => FaustArtifact;
    createDSPFactoryFromBoxes: (
        name: string,
        box: number,
        args: string,
        internalMemory: boolean,
    ) => FaustArtifact;
    createDSPFactoryFromSignals: (
        name: string,
        signals: number,
        count: number,
        args: string,
        internalMemory: boolean,
    ) => FaustArtifact;
    createLibContext: () => void;
    destroyLibContext: () => void;
    deleteDSPFactory: (factory: number) => void;
    getErrorAfterException: () => string;
    cleanupAfterException: () => void;
};

/** The marshalling between the interpreter's memory and the compiler's. */
type FaustShim = {
    attach: (m: FaustModule, memory: WebAssembly.Memory) => void;
    beginScope: () => void;
    endScope: () => void;
};

let faust: Promise<{ lib: FaustLib; mod: FaustModule }> | null = null;
let faustShim: FaustShim | null = null;
/**
 * Whether the compiler currently has a lib context -- the arena a box or signal
 * tree is built in.
 *
 * **It is opened and never closed, and that is deliberate.** The native path
 * brackets every def with `createLibContext`..`destroyLibContext`
 * (`faust::compiler`). Here, destroying it *poisons the next one*: a def built
 * afterwards loses the term merging Faust's hash-consing does, so a graph that
 * shares a subterm stops sharing it and a recursion over it never terminates --
 * reported as a stack overflow inside the compiler, with nothing pointing back
 * at the def that closed the previous context. Reproduced down to two defs (a
 * box with a `rec`, then anything recursive) and gone the moment the destroy
 * goes. So the page keeps one arena for its whole life instead, which also
 * costs less than one per def.
 *
 * Two things take it away underneath us, and both are tracked here rather than
 * discovered: compiling **source** allocates and destroys a context of its own
 * (Faust's `createFactory` does it), and so does the compiler's own cleanup
 * after an exception.
 */
let contextLive = false;

/**
 * Loads the compiler once, on the first `/def_send faust`, and points the
 * marshalling shim at it.
 *
 * The shim is what lets the *server's* JSON interpreters -- `faust::boxes` and
 * `faust::signals`, running in this Worker's own wasm -- drive this compiler:
 * their `Cbox*`/`Csig*` calls are imports of the NRT bundle, bound in
 * `faust-env.js` and marshalled in `faust-shim.js`. The two modules do not
 * share an address space, which is the whole reason the shim exists.
 */
function compiler(): Promise<{ lib: FaustLib; mod: FaustModule }> {
    if (faust === null) {
        faust = (async () => {
            const base = new URL("../vendor/faust/", import.meta.url);
            const glue = (await import(
                /* @vite-ignore */ new URL("libfaust-wasm.js", base).href
            )) as {
                default: (opts: { locateFile: (p: string) => string }) => Promise<FaustModule>;
            };
            // An ES module has no `document.currentScript`, so the glue cannot
            // find its own .wasm and .data on its own.
            const mod = await glue.default({
                locateFile: (p: string) => new URL(p, base).href,
            });
            // The interpreter's memory has to exist before the shim can read a
            // label out of it, and it is the decoder bundle's.
            await load();
            const shim = (await import(
                /* @vite-ignore */ new URL("../nrt/faust-shim.js", import.meta.url).href
            )) as FaustShim;
            shim.attach(mod, decoderMemory as WebAssembly.Memory);
            faustShim = shim;
            return { lib: new mod.libFaustWasm(), mod };
        })();
    }
    return faust;
}

/** A file being streamed: its shape, remembered so a span costs one read. */
/** How many bytes of the head are enough to find the format and the samples
 *  in any ordinary file. One with a very large metadata chunk before its
 *  samples needs more, and the parser says so rather than guessing. */
const HEAD_BYTES = 4096;

/** Where a sound file's samples are, read from its head by the server
 *  crate's parser (`dsp::pcm`: a WAV, an RF64 or a W64), kept per path. */
type Shape = ReturnType<Decoder["soundShape"]>;

const shapes = new Map<string, Shape>();

/**
 * A file being written a run at a time, by `/buffer_write` or by a `DiskOut`:
 * how many body bytes are in it so far, and the first failure, which a
 * `/buffer_write` reports at its end since its runs are not answered. Only
 * the count is held -- the samples go to storage as they arrive, which is the
 * whole point of streaming them.
 */
interface Streamed {
    bytes: number;
    failed?: string;
}
const writes = new Map<string, Streamed>();
const recordings = new Map<string, Streamed>();

/** The work under way on each path, so that a write and a read of one file
 *  never hold its access handle at once: a second handle on a file is
 *  refused while the first is open, and the requests are handled
 *  concurrently. Each path's work runs in the order it was asked for. */
const queues = new Map<string, Promise<unknown>>();

function serial<T>(path: string, work: () => Promise<T>): Promise<T> {
    const before = queues.get(path) ?? Promise.resolve();
    const done = before.then(work, work);
    const tail = done.catch(() => {});
    queues.set(path, tail);
    void tail.then(() => {
        if (queues.get(path) === tail) queues.delete(path);
    });
    return done;
}


/** The records and the tables of every folder, as they are in the storage. */
async function storeFiles(request: StoreRequest): Promise<KeptFile[]> {
    const paths: string[] = [];
    for (const folder of request.folders) {
        const at = folder.replace(/\/+$/, "");
        for (const kind of request.kept.folders) {
            const names = await listDirectory(`${at}/${kind}`);
            paths.push(...names.filter((n) => n.endsWith(".json")).map((n) => `${at}/${kind}/${n}`));
        }
        paths.push(...request.kept.files.map((file) => `${at}/${file}`));
    }
    const read = async (path: string): Promise<KeptFile | null> => {
        try {
            return { path, text: new TextDecoder().decode(await readFile(path)) };
        } catch {
            // a table that is not there, or a record gone since it was listed
            return null;
        }
    };
    return (await Promise.all(paths.map(read))).filter((file) => file !== null);
}

/** Puts the records in the storage as the engine has them, making the folders
 *  they are in. */
async function keep(files: KeptFile[]): Promise<void> {
    for (const { path, text } of files) {
        if (text === undefined) {
            await removeFile(path);
            continue;
        }
        const folder = path.slice(0, path.lastIndexOf("/"));
        if (folder !== "") await makeDirectory(folder);
        await writeFile(path, new TextEncoder().encode(text));
    }
}

async function shapeOf(path: string): Promise<Shape> {
    const known = shapes.get(path);
    if (known !== undefined) return known;
    // The framing is the server crate's (`dsp::pcm`): a WAV, an RF64 or a
    // W64, read from the head of a file whose whole length is known.
    const { soundShape } = await load();
    const [head, size] = await serial(path, async () =>
        [await readRange(path, 0, HEAD_BYTES), await sizeOf(path)] as const);
    const shape = soundShape(head, path, size);
    shapes.set(path, shape);
    return shape;
}

async function handle(request: Request, post: (r: Response, t?: Transferable[]) => void) {
    if (request.type === "ping") {
        post({ type: "ready" });
        return;
    }
    if (request.type === "store") {
        try {
            post({ type: "store", ticket: request.ticket, files: await storeFiles(request) });
        } catch (e) {
            post({ type: "store", ticket: request.ticket, files: [], error: message(e) });
        }
        return;
    }
    if (request.type === "keep") {
        try {
            // in the order they were made: one record may be written twice
            await serial("defs", () => keep(request.files));
            post({ type: "keep", ticket: request.ticket });
        } catch (e) {
            post({ type: "keep", ticket: request.ticket, error: message(e) });
        }
        return;
    }
    if (request.type === "render") {
        try {
            const result = await renderToFile(await loadRenderer(), request, opfsFiles(),
                (done, total) => post({ type: "render-progress", ticket: request.ticket, done, total }));
            post({ type: "render", ticket: request.ticket, result });
        } catch (e) {
            post({ type: "render", ticket: request.ticket, error: message(e) });
        }
        return;
    }
    if (request.type === "shape") {
        try {
            const shape = await shapeOf(request.path);
            post({
                type: "shape",
                ticket: request.ticket,
                channels: shape.channels,
                sampleRate: shape.sampleRate,
                frames: shape.frames,
            });
        } catch (e) {
            post({ type: "shape", ticket: request.ticket, error: message(e) });
        }
        return;
    }
    if (request.type === "span") {
        try {
            const shape = await shapeOf(request.path);
            const at = shape.dataOffset + request.frame * shape.blockAlign;
            const want = request.frames * shape.blockAlign;
            const body = await serial(request.path, () => readRange(request.path, at, want));
            // A span is not a file until it has a header of its own -- and it
            // has to become one, because the decode belongs to the server's
            // decoder rather than to anything written here. The header is the
            // server crate's too, laid out as the file is.
            const header = shape.spanHeader(body.byteLength);
            const file = new Uint8Array(header.byteLength + body.byteLength);
            file.set(header, 0);
            file.set(body, header.byteLength);
            const { decodeAudio } = await load();
            const decoded = decodeAudio(
                file,
                "wav",
                request.path,
                0,
                0,
                new Uint32Array(0),
            );
            post(
                {
                    type: "span",
                    ticket: request.ticket,
                    samples: decoded.samples,
                    frames: decoded.frames,
                },
                [decoded.samples.buffer],
            );
        } catch (e) {
            post({ type: "span", ticket: request.ticket, error: message(e) });
        }
        return;
    }
    if (request.type === "faust") {
        try {
            const result = await compile(request);
            post(result, "bytes" in result ? [result.bytes] : []);
        } catch (e) {
            post({ type: "faust", ticket: request.ticket, error: message(e) });
        }
        return;
    }
    if (request.type === "faust-heap") {
        // Zero until something has compiled: the compiler is imported on the
        // first def, and asking must not be what brings it in.
        const held = faust === null ? 0 : (await faust).mod.HEAP32.buffer.byteLength;
        post({ type: "faust-heap", ticket: request.ticket, bytes: held, reloads });
        return;
    }
    if (request.type === "put") {
        const { path, bytes } = request;
        try {
            await serial(path, () => writeFile(path, bytes));
            post({ type: "write", ticket: request.ticket });
        } catch (e) {
            post({ type: "write", ticket: request.ticket, error: message(e) });
        }
        return;
    }
    if (request.type === "write") {
        const { path } = request;
        const fresh = !writes.has(path);
        const state = writes.get(path) ?? { bytes: 0 };
        writes.set(path, state);
        try {
            const { encodeWavFrames, soundHeader } = await load();
            // The header's length is the container's, whatever the body's.
            const head = soundHeader(path, request.container, request.channels,
                request.sampleRate, request.format, 0).byteLength;
            const body = request.samples.length > 0
                ? encodeWavFrames(request.samples, request.format)
                : new Uint8Array(0);
            const at = head + state.bytes;
            state.bytes += body.byteLength;
            const runs = body.byteLength > 0 ? [{ at, bytes: body }] : [];
            if (!request.final) {
                // No acknowledgement per run, only at the end: the runs are
                // ordered by the port itself, and an ack for an early run
                // arriving after the last one was posted would answer the
                // command before the file exists. A failure waits for it.
                // A directory that is not there refuses the write.
                await serial(path, () => writeAt(path, runs, fresh)).catch((e) => {
                    state.failed ??= message(e);
                });
                return;
            }
            writes.delete(path);
            if (state.failed !== undefined) throw new Error(state.failed);
            // The framing is the server crate's, bound here rather than written
            // in TypeScript: a second int16 rounding is a second answer, and a
            // file that differs by a bit between a tab and a window is exactly
            // the divergence nothing names.
            const header = soundHeader(path, request.container, request.channels,
                request.sampleRate, request.format, state.bytes);
            await serial(path, () => writeAt(path, [...runs, { at: 0, bytes: header }], fresh));
            post({ type: "write", ticket: request.ticket });
        } catch (e) {
            writes.delete(path);
            post({ type: "write", ticket: request.ticket, error: message(e) });
        }
        return;
    }
    if (request.type === "record") {
        const { path } = request;
        const fresh = !recordings.has(path);
        const take = recordings.get(path) ?? { bytes: 0 };
        recordings.set(path, take);
        if (request.final) recordings.delete(path);
        try {
            const { encodeWavFrames, soundHeader } = await load();
            const body = request.samples.length > 0
                ? encodeWavFrames(request.samples, request.format)
                : new Uint8Array(0);
            const head = soundHeader(path, "", request.channels, request.sampleRate,
                request.format, 0).byteLength;
            const at = head + take.bytes;
            take.bytes += body.byteLength;
            // The run goes where the body ends and the header is written
            // again over the first bytes, so the file is valid at every
            // moment -- a take that is only correct once it ends is a take
            // that is lost when a tab closes -- and the worker holds one run,
            // whatever the take's length. The container is the path's, as a
            // native `DiskOut`'s is.
            const header = soundHeader(path, "", request.channels, request.sampleRate,
                request.format, take.bytes);
            const runs = body.byteLength > 0 ? [{ at, bytes: body }] : [];
            // a directory that is not there refuses the write
            await serial(path, () => writeAt(path, [...runs, { at: 0, bytes: header }], fresh));
            post({ type: "record", ticket: request.ticket });
        } catch (e) {
            post({ type: "record", ticket: request.ticket, error: message(e) });
        }
        return;
    }
    const { ticket, path } = request;
    try {
        const bytes = await serial(path, () => readFile(path));
        const { decodeAudio } = await load();
        const decoded = decodeAudio(
            bytes,
            extensionOf(path),
            path,
            request.fileStart,
            request.numFrames,
            Uint32Array.from(request.channels),
        );
        post(
            {
                type: "read",
                ticket,
                samples: decoded.samples,
                channels: decoded.channels,
                frames: decoded.frames,
                sampleRate: decoded.sampleRate,
            },
            [decoded.samples.buffer],
        );
    } catch (e) {
        post({ type: "read", ticket, error: message(e) });
    }
}

/**
 * What a compilation that ran out of **call stack** says.
 *
 * Not the arena and not Emscripten's shadow stack (the compiler is linked with
 * `STACK_SIZE=8MB`, the same order as a native thread's): wasm frames sit on
 * the JavaScript engine's own stack, which is about a megabyte, and libfaust
 * recurses over the term graph of everything compiled so far. A native server
 * never meets this -- it gets a whole thread's stack, and a fresh lib context
 * per def besides.
 */
const OUT_OF_STACK = /stack overflow|call stack size exceeded/i;

/**
 * Throws the compiler away, so the next def is compiled by a fresh instance.
 *
 * This is the one way out of an exhausted stack that the page actually has.
 * The context cannot be destroyed and reopened -- that poisons the next def
 * (see `contextLive`) -- but a whole new Emscripten instance has a new memory,
 * a new arena and a new context, and poisons nothing, because the poisoning
 * was always a *destroyed* context and not a second one. It costs an
 * instantiation, and that is cheaper than it looks: the fetch is in cache and
 * the module is already compiled, so twelve distinct recursive signal defs in a
 * row -- six of these between them -- average 18 ms each, against the 9 ms a def
 * that never overflows costs (`tests/faust-arena.html`). `/def_send faust` has
 * always answered late besides.
 */
function discardCompiler(): void {
    faust = null;
    faustShim = null;
    contextLive = false;
    reloads++;
}

/** How many compilers this Worker has been through -- reported by
 *  `faust-heap`, and how `tests/faust-arena.html` says what a tab pays. */
let reloads = 0;

/**
 * Compiles one def and hands back a module the engine can link.
 *
 * `internalMemory` is false: the module must import `env.memory` so it can be
 * instantiated against the engine's own. `-ftz 2` is the same flag a native
 * factory is compiled with, so a decaying tail cannot strand either thread in
 * subnormal math -- the architecture-independent half of the denormal rule, and
 * one of the places the two builds have to agree exactly.
 *
 * A def that exhausts the call stack is compiled again in a **fresh compiler**
 * and only then reported as failed: the accumulated term graph is what ran the
 * stack out, and nothing about the def itself was wrong. Retried once, never
 * twice -- a def that overflows a compiler that has compiled nothing is a def
 * too deep for a tab, and saying so is the honest answer.
 */
async function compile(request: FaustRequest): Promise<Response> {
    const key = await contentKey(request);
    if (key !== null) {
        const hit = await fromCache(key);
        if (hit !== null) return { type: "faust", ticket: request.ticket, ...hit };
    }
    let result = await compileOnce(request);
    const failure = result.type === "faust" && "error" in result ? result.error : "";
    if (OUT_OF_STACK.test(failure)) {
        discardCompiler();
        result = await compileOnce(request);
    }
    if (key !== null && result.type === "faust" && "bytes" in result) {
        await toCache(key, result.bytes, result.json);
    }
    return result;
}

// ---- the cache of compiled defs ----
//
// A native server keeps an ephemeral def's bitcode in its temp directory,
// under the def's content, so the same expression evaluated again skips the
// compile (`faust::cache::content_key`). The page keeps the compiled module
// and the compiler's JSON in its own storage, in a directory of the same name
// -- and a hit skips more here than there: the compiler itself, megabytes this
// Worker never has to load.

/** Where, at the root of the page's storage. */
const EPHEMERAL_DIR = "clausters-tmpdefs";

/** How many files it keeps -- a module and its JSON per def -- oldest out first. */
const EPHEMERAL_KEEP = 512;

let compilerVersion: Promise<string | null> | null = null;

/**
 * Which Faust compiled what is cached: the commit the vendored compiler was
 * built from, written beside it at build time. Read rather than asked of the
 * compiler, which a hit never loads. `null` when it is not there -- a compiler
 * built before the stamp existed -- and then nothing is cached at all, since a
 * module from another compiler must never reach the engine.
 */
function version(): Promise<string | null> {
    compilerVersion ??= (async () => {
        try {
            const reply = await fetch(new URL("../vendor/faust/version", import.meta.url));
            if (!reply.ok) return null;
            const stamp = (await reply.text()).trim();
            return stamp.length > 0 && stamp !== "unknown" ? stamp : null;
        } catch {
            return null;
        }
    })();
    return compilerVersion;
}

/**
 * The key a def is cached under: the compiler's version, the format, the
 * compiler's arguments and the payload, hashed -- never the name, which is new
 * on every send. `null` when the def is not one to cache or the page cannot.
 */
async function contentKey(request: FaustRequest): Promise<string | null> {
    if (request.cached !== true) return null;
    if (typeof crypto === "undefined" || crypto.subtle === undefined) return null;
    if (typeof navigator === "undefined" || navigator.storage === undefined) return null;
    const stamp = await version();
    if (stamp === null) return null;
    const text = `${stamp}\n${request.kind}\n${FAUST_ARGS}\n${request.def}`;
    const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text)));
    return Array.from(digest.subarray(0, 16), (b) => b.toString(16).padStart(2, "0")).join("");
}

/** A def compiled before from the same content, or `null` on a miss. */
async function fromCache(key: string): Promise<{ bytes: ArrayBuffer; json: string } | null> {
    try {
        const json = new TextDecoder().decode(await readFile(`${EPHEMERAL_DIR}/${key}.json`));
        const module = await readFile(`${EPHEMERAL_DIR}/${key}.wasm`);
        const bytes = module.buffer.slice(
            module.byteOffset,
            module.byteOffset + module.byteLength,
        ) as ArrayBuffer;
        return { bytes, json };
    } catch {
        return null;
    }
}

/**
 * Keeps a fresh compile. The module goes first and the JSON last, so a JSON
 * that is there names a module that is whole. Best-effort: a write that fails
 * only means the next identical def compiles again.
 */
async function toCache(key: string, bytes: ArrayBuffer, json: string): Promise<void> {
    try {
        await makeDirectory(EPHEMERAL_DIR);
        await writeFile(`${EPHEMERAL_DIR}/${key}.wasm`, new Uint8Array(bytes));
        await writeFile(`${EPHEMERAL_DIR}/${key}.json`, new TextEncoder().encode(json));
        await trimDirectory(EPHEMERAL_DIR, EPHEMERAL_KEEP);
    } catch {
        // Nothing to undo: a miss next time.
    }
}

async function compileOnce(request: FaustRequest): Promise<Response> {
    const { ticket } = request;
    const { lib, mod } = await compiler();
    let out: FaustArtifact;
    try {
        out = await factory(lib, mod, request);
    } catch (e) {
        // Two reports, and neither is enough alone. The compiler keeps its own
        // message and hands it over here; but when the throw is *ours* -- the
        // marshalling refusing something -- that message says "stack overflow",
        // which is what `getErrorAfterException` answers for any exception it
        // did not raise itself. So both travel, and the def's name with them.
        const inside = lib.getErrorAfterException().trim();
        const outside = message(e).trim();
        // `cleanupAfterException` is `global::destroy()` under another name.
        lib.cleanupAfterException();
        contextLive = false;
        const error = inside && inside !== outside ? `${inside} (${outside})` : outside || inside;
        return { type: "faust", ticket, error };
    }
    if (!out.cfactory) {
        const error = lib.getErrorAfterException() || "the Faust compiler produced no factory";
        lib.cleanupAfterException();
        return { type: "faust", ticket, error };
    }
    // The factory has given up its binary; the compiler need not keep it.
    lib.deleteDSPFactory(out.cfactory);
    const { stripFaustData } = await load();
    const stripped = stripFaustData(Uint8Array.from(out.data));
    // The bytes travel, not a `WebAssembly.Module`. A Module is
    // structured-cloneable and posting one into an AudioWorklet *appears* to
    // work -- the send succeeds and the message is then dropped on arrival, with
    // no error raised on either side -- because a worklet is not in this
    // Worker's agent cluster. So the worklet compiles them itself: a Faust
    // module is a couple of kilobytes, which is microseconds once per def,
    // against a silence nothing reports.
    const bytes = stripped.buffer.slice(
        stripped.byteOffset,
        stripped.byteOffset + stripped.byteLength,
    ) as ArrayBuffer;
    return { type: "faust", ticket, bytes, json: out.json };
}

/** The compiler arguments both builds use. `-ftz 2` is the one that matters. */
const FAUST_ARGS = "-ftz 2";

/**
 * The three def formats, each to its own entry point -- the same three a native
 * server has, and the reason the whole shim exists.
 *
 * Source goes straight in. A box tree and a signal tree are read by
 * `faust::boxes` and `faust::signals`, in this Worker's wasm: the *server's*
 * interpreters, not a second reading of the schema written in TypeScript. What
 * they build lives in the compiler's arena, so it is only valid between
 * `createLibContext` and `destroyLibContext` -- the factory is made inside that
 * bracket too, exactly as the native path does it.
 */
async function factory(
    lib: FaustLib,
    mod: FaustModule,
    request: FaustRequest,
): Promise<FaustArtifact> {
    const { name, def } = request;
    const { faustBoxFromJson, faustSignalsFromJson } = await load();
    // Everything the interpreter hands the compiler -- a label, an `fconst`
    // name, a waveform's values -- has to outlive the whole construction, not
    // the call that took it. The scope is what holds it; see faust-shim.js,
    // which says what happens when it does not.
    faustShim?.beginScope();
    if (!contextLive) {
        lib.createLibContext();
        contextLive = true;
    }
    try {
        if (request.kind === "signals") {
            const handles = faustSignalsFromJson(def);
            // The outputs are the compiler's own handles; it wants them in its
            // own heap, one word each.
            const at = mod._malloc(handles.length * 4);
            try {
                for (let i = 0; i < handles.length; i++) mod.HEAP32[at / 4 + i] = handles[i]!;
                return lib.createDSPFactoryFromSignals(
                    name,
                    at,
                    handles.length,
                    FAUST_ARGS,
                    false,
                );
            } finally {
                mod._free(at);
            }
        }
        // Source included: a program becomes a box through the schema's own
        // escape hatch (`{"op": "faust", "src": ...}`, which is `CDSPToBoxes`),
        // so all three formats reach the compiler the same way and the page
        // keeps one arena. Compiling source through `createDSPFactory` instead
        // works, but it allocates and destroys a context of its own, and a
        // destroyed context is what poisons the next one -- see `contextLive`.
        const tree = request.kind === "source" ? JSON.stringify({ op: "faust", src: def }) : def;
        return lib.createDSPFactoryFromBoxes(name, faustBoxFromJson(tree), FAUST_ARGS, false);
    } finally {
        // No `destroyLibContext` here: see `contextLive`.
        faustShim?.endScope();
    }
}

const message = (e: unknown) => String(e instanceof Error ? e.message : e);

// Two doors, the same handler behind both. The worklet's port is the one that
// matters (it skips the main thread's event loop, which is busy drawing);
// `self` is the fallback for a browser that will not transfer a port into an
// AudioWorklet, and for the boot handshake that finds out which it is.
self.onmessage = (event: MessageEvent) => {
    const data = event.data as Request | { type: "port"; port: MessagePort };
    if (data.type === "port") {
        const port = data.port;
        port.onmessage = (e: MessageEvent) =>
            void handle(e.data as Request, (r, t) => port.postMessage(r, t ?? []));
        port.start();
        return;
    }
    void handle(data, (r, t) => (self as unknown as Worker).postMessage(r, t ?? []));
};
