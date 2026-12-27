/**
 * **The editing applications' half of a page**: the host's applications'
 * build, loaded in a page that is cross-origin isolated, and the workers its
 * applications run their threads on.
 *
 * The build is one module over one shared memory. The page compiles it once
 * and keeps the module and the memory, so that every thread the application
 * spawns (`clausters_core::platform::threads::spawn`) is a worker that instantiates the
 * same module over the same memory (`apps-thread.ts`).
 *
 * @module
 */

import { type FaustJob, compileFaustDef } from "../engine/faust-compiler.ts";
import { engraverUrlOf } from "../notation/_verovio.ts";

type HostGlue = typeof import("../gui-host/clausters_gui.js");

/** What a thread posts the page (`apps-thread.ts`). */
interface ThreadSays {
    /** A thread it spawns, which only the page can make. */
    spawn?: { name: string; body: number };
    /** Its engine's processing half, for the page's output. */
    engine?: number;
    channels?: number;
    /** The host whose loop is woken. */
    said?: number;
    /** A Faust def its engine was sent, to compile. */
    faust?: FaustJob & { ticket: number };
    /** How many inputs its engine asks the browser for. */
    input?: number;
}

/** **Where the applications' engine plays**, once the page made its worklet. */
export interface AppsOutput {
    context: AudioContext;
    node: AudioWorkletNode;
}

let outputReady: (output: AppsOutput) => void = () => {};
/** The applications' engine's output, made when the application opens it. */
const output: Promise<AppsOutput> = new Promise((resolve) => {
    outputReady = resolve;
});

/**
 * **The applications' engine's output**, once the application opened its
 * engine and the page made its worklet: what an engine over the host
 * (`host-engine.ts`) plays on and reads its clock anchor from.
 */
export function appsOutput(): Promise<AppsOutput> {
    return output;
}

/** A thread's stack, in bytes: a render decodes and writes on it. */
const THREAD_STACK = 4 * 1024 * 1024;

/**
 * **The applications' build of the host, instantiated**, with the page's
 * hook that makes its threads installed before it can need one.
 */
export async function appsHost(
    context: () => Promise<AudioContext>,
): Promise<{ glue: HostGlue; init: () => Promise<unknown> }> {
    const glueUrl = new URL("../gui-host-apps/clausters_gui.js", import.meta.url).href;
    const glue = await import(glueUrl) as HostGlue;
    const wasmUrl = new URL("../gui-host-apps/clausters_gui_bg.wasm", import.meta.url);
    const module = await WebAssembly.compileStreaming(fetch(wasmUrl));
    let memory: WebAssembly.Memory | null = null;
    /** The worker that answers the threads' calls into the page's storage. */
    let files: Worker | null = null;
    /** The worker that answers the threads' calls into the engraver. */
    let engraver: Worker | null = null;
    /** A worker named `name` that runs the body at `body`; whether it was made. */
    const spawn = (name: string, body: number): boolean => {
        if (memory === null) return false;
        try {
            const worker = new Worker(new URL("./apps-thread.js", import.meta.url), {
                type: "module",
                name,
            });
            worker.onerror = (event) => console.error(`clausters: thread ${name}: ${event.message}`);
            // what the thread asks of the page: a thread of its own, its
            // engine on the page's output, its host's loop woken, a def compiled
            worker.onmessage = (event: MessageEvent<ThreadSays>) => {
                const { spawn: thread, engine, channels, said, faust, input } = event.data;
                if (thread !== undefined) {
                    spawn(thread.name, thread.body);
                } else if (said !== undefined) {
                    (glue as unknown as { apps_said(host: number): void }).apps_said(said);
                } else if (faust !== undefined) {
                    void compileFaust(glue, faust);
                } else if (input !== undefined) {
                    void openInput(glue, input);
                } else if (engine !== undefined && memory !== null) {
                    void startEngine(context, module, memory, engine, channels ?? 2);
                }
            };
            // the thread's own line to the file worker
            const line = new MessageChannel();
            files ??= filesWorker(memory);
            files.postMessage({ port: line.port1 }, [line.port1]);
            const engraving = new MessageChannel();
            engraver ??= engraverWorker(memory);
            engraver.postMessage({ port: engraving.port1 }, [engraving.port1]);
            worker.postMessage({
                glue: glueUrl, module, memory, body, stack: THREAD_STACK,
                files: line.port2, engraver: engraving.port2,
            }, [line.port2, engraving.port2]);
            return true;
        } catch (error) {
            console.error(`clausters: no worker for thread ${name}: ${String(error)}`);
            return false;
        }
    };
    (globalThis as { __claustersApps?: unknown }).__claustersApps = { spawn };
    const init = async () => {
        const exports = await (glue.default as (options: { module_or_path: WebAssembly.Module }) => Promise<{ memory: WebAssembly.Memory }>)({
            module_or_path: module,
        });
        memory = exports.memory;
        // the rate the application's engine runs at is the page's audio's
        try {
            (glue as unknown as { apps_engine_rate(rate: number): void })
                .apps_engine_rate((await context()).sampleRate);
        } catch (error) {
            console.warn(`clausters: no audio for the applications: ${String(error)}`);
        }
        return exports;
    };
    return { glue, init };
}

/**
 * **A Faust def for the applications' engine**, compiled by the page's compiler
 * and answered to the host, whose threads link it (`apps-faust.ts`).
 */
async function compileFaust(glue: HostGlue, job: FaustJob & { ticket: number }): Promise<void> {
    const { apps_faust_compiled: answer } = glue as unknown as {
        apps_faust_compiled(ticket: number, module: Uint8Array, json: string, failed?: string): void;
    };
    try {
        const { bytes, json } = await compileFaustDef(job);
        answer(job.ticket, new Uint8Array(bytes), json);
    } catch (error) {
        answer(job.ticket, new Uint8Array(0), "", error instanceof Error ? error.message : String(error));
    }
}

/** The page's file worker, over the shared memory (`apps-files.ts`). */
function filesWorker(memory: WebAssembly.Memory): Worker {
    const worker = new Worker(new URL("./apps-files.js", import.meta.url), { type: "module", name: "files" });
    worker.onerror = (event) => console.error(`clausters: the files worker: ${event.message}`);
    worker.postMessage({ memory });
    return worker;
}

/**
 * The page's engraver worker, over the shared memory (`apps-engraver.ts`): made
 * with the first thread, and it fetches verovio only when it is first asked.
 */
function engraverWorker(memory: WebAssembly.Memory): Worker {
    const worker = new Worker(new URL("./apps-engraver.js", import.meta.url), { type: "module", name: "engraver" });
    worker.onerror = (event) => console.error(`clausters: the engraver worker: ${event.message}`);
    worker.postMessage({ memory, url: engraverUrlOf() });
    return worker;
}

/**
 * **The application's engine on the page's output**: an AudioWorkletNode
 * whose processor instantiates the module over the shared memory and
 * processes the engine at `engine` (`apps-worklet.ts`), into the context's
 * destination.
 */
async function startEngine(
    context: () => Promise<AudioContext>,
    module: WebAssembly.Module,
    memory: WebAssembly.Memory,
    engine: number,
    channels: number,
): Promise<void> {
    const ctx = await context();
    await ctx.audioWorklet.addModule(new URL("./apps-worklet.js", import.meta.url));
    const node = new AudioWorkletNode(ctx, "clausters-apps", {
        // the microphone, once it is asked for: one channel is heard on both
        numberOfInputs: 1,
        channelCount: 2,
        channelCountMode: "explicit",
        channelInterpretation: "speakers",
        numberOfOutputs: 1,
        outputChannelCount: [channels],
        processorOptions: { module, memory, engine, channels, stack: THREAD_STACK },
    });
    node.connect(ctx.destination);
    outputReady({ context: ctx, node });
    if (ctx.state === "suspended") await ctx.resume().catch(() => {});
}

/**
 * How late what `context` plays is heard, in seconds.
 *
 * **Firefox is not asked**: the first read of `outputLatency` never returns in
 * some pages, about one in twenty, and the page's thread stays in it. What it
 * answers where it does is taken instead, 40 ms.
 */
function outputLatency(context: AudioContext): number {
    return navigator.userAgent.includes("Firefox/") ? 0.04 : context.outputLatency || 0;
}

/**
 * **The microphone, into the applications' engine**: asked of the browser when
 * a track is first armed or monitored, with none of the processing a call
 * wants, and what became of it answered to the engine with how late what is
 * played along with it is read.
 */
async function openInput(glue: HostGlue, channels: number): Promise<void> {
    const { apps_engine_inputs: answer } = glue as unknown as {
        apps_engine_inputs(channels: number, roundTrip: number): void;
    };
    try {
        const { context, node } = await appsOutput();
        const stream = await navigator.mediaDevices.getUserMedia({
            audio: {
                channelCount: channels,
                echoCancellation: false,
                noiseSuppression: false,
                autoGainControl: false,
            },
        });
        context.createMediaStreamSource(stream).connect(node);
        const read = (stream.getAudioTracks()[0]?.getSettings() as { latency?: number } | undefined)?.latency;
        answer(channels, context.baseLatency + outputLatency(context) + (read ?? 0));
    } catch (error) {
        console.warn(`clausters: no input for the applications: ${String(error)}`);
        answer(-1, 0);
    }
}
