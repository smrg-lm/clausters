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
    /** Its engine is to be booted, and the output it plays on made for it. */
    output?: OutputAsk;
    /** Its engine's processing half, for that output. */
    engine?: number;
    channels?: number;
    /** The host whose loop is woken. */
    said?: number;
    /** A Faust def its engine was sent, to compile. */
    faust?: FaustJob & { ticket: number };
    /** How many inputs its engine asks the browser for, and of which device. */
    input?: number;
    device?: string;
}

/**
 * What the applications' engine is to run with: a rate in Hz, a period in
 * frames, how many outputs and the output device by name, each the browser's
 * own where it is zero or empty. `exact` is a reader's change, refused where
 * the browser does not take it.
 */
interface OutputAsk {
    rate: number;
    period: number;
    channels: number;
    device: string;
    exact: boolean;
}

/** **Where the applications' engine plays**, once the page made its worklet. */
export interface AppsOutput {
    context: AudioContext;
    node: AudioWorkletNode;
}

let outputReady: (output: AppsOutput) => void = () => {};
/** The applications' engine's first output, made when the application opens it. */
const firstOutput: Promise<AppsOutput> = new Promise((resolve) => {
    outputReady = resolve;
});
/** The one it plays on now; `null` while it is booted. */
let output: AppsOutput | null = null;
const followers = new Set<(output: AppsOutput) => void>();

/**
 * **The applications' engine's output**, once the application opened its
 * engine and the page made its worklet: what an engine over the host
 * (`host-engine.ts`) plays on and reads its clock anchor from.
 */
export async function appsOutput(): Promise<AppsOutput> {
    return output ?? firstOutput;
}

/** Tells `follower` each output the engine goes on in, booted again. */
export function onAppsOutput(follower: (output: AppsOutput) => void): void {
    followers.add(follower);
}

/** A thread's stack, in bytes: a render decodes and writes on it. */
const THREAD_STACK = 4 * 1024 * 1024;

/**
 * **The applications' build of the host, instantiated**, with the page's
 * hook that makes its threads installed before it can need one. Its engine
 * plays in `page`, the context of the page's own engine, where there is one
 * and the reader chose nothing else for it.
 */
export async function appsHost(
    page: AudioContext | null,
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
                const { spawn: thread, output: ask, engine, channels, said, faust, input } = event.data;
                if (thread !== undefined) {
                    spawn(thread.name, thread.body);
                } else if (said !== undefined) {
                    (glue as unknown as { apps_said(host: number): void }).apps_said(said);
                } else if (faust !== undefined) {
                    void compileFaust(glue, faust);
                } else if (input !== undefined) {
                    void openInput(glue, input, event.data.device ?? "");
                } else if (ask !== undefined) {
                    void openOutput(glue, page, ask);
                } else if (engine !== undefined && memory !== null) {
                    startEngine(module, memory, engine, channels ?? 2);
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
    (globalThis as { __claustersApps?: unknown }).__claustersApps = { spawn, devices };
    const init = async () => {
        const exports = await (glue.default as (options: { module_or_path: WebAssembly.Module }) => Promise<{ memory: WebAssembly.Memory }>)({
            module_or_path: module,
        });
        memory = exports.memory;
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

/** The context the applications' engine plays in, and what it was made for. */
let playing: { context: AudioContext; own: boolean; made: string } | null = null;

/**
 * **The output the applications' engine is to play on**, made or found, and
 * answered: the rate and the width it has, or why there is none. What the
 * engine before it played on is let go of first, and its context closed once
 * another takes its place.
 */
async function openOutput(glue: HostGlue, page: AudioContext | null, ask: OutputAsk): Promise<void> {
    const { apps_engine_output: answer } = glue as unknown as {
        apps_engine_output(rate: number, channels: number, failed?: string): void;
    };
    const before = output;
    output = null;
    before?.node.disconnect();
    closeInput();
    try {
        const last = playing;
        const next = await outputFor(page, ask);
        const most = next.context.destination.maxChannelCount;
        const channels = ask.channels || 2;
        if (channels > most && ask.exact) {
            if (next !== last && next.own) void next.context.close();
            throw new Error(`the output has ${most} channels, not ${channels}`);
        }
        await next.context.audioWorklet.addModule(new URL("./apps-worklet.js", import.meta.url));
        playing = next;
        if (last !== null && last !== next && last.own) {
            await ended(before?.node);
            await last.context.close();
        }
        if (channels <= most) next.context.destination.channelCount = channels;
        answer(next.context.sampleRate, Math.min(channels, most));
    } catch (error) {
        answer(0, 0, error instanceof Error ? error.message : String(error));
    }
}

/**
 * The context for `ask`: the page's own engine's where nothing is asked of
 * it, the one there is where it was made for the same, another otherwise.
 */
async function outputFor(page: AudioContext | null, ask: OutputAsk): Promise<NonNullable<typeof playing>> {
    const made = JSON.stringify([ask.rate, ask.period, ask.device]);
    if (playing?.made === made && playing.context.state !== "closed") return playing;
    const plain = ask.rate === 0 && ask.period === 0 && ask.device === "";
    if (plain && page !== null && page.state !== "closed") return { context: page, own: false, made };
    const options: AudioContextOptions = {};
    if (ask.rate > 0) options.sampleRate = ask.rate;
    if (ask.period > 0) options.latencyHint = ask.period / (ask.rate || 48_000);
    let context: AudioContext;
    try {
        context = new AudioContext(options);
    } catch (error) {
        if (ask.exact) throw error;
        context = new AudioContext();
    }
    if (ask.device !== "") {
        try {
            await playOn(context, ask.device);
        } catch (error) {
            if (ask.exact) {
                void context.close();
                throw error;
            }
        }
    }
    return { context, own: true, made };
}

/** `context` heard on the output device named `name`, where the browser has a way. */
async function playOn(context: AudioContext, name: string): Promise<void> {
    const { setSinkId } = context as unknown as { setSinkId?: (id: string) => Promise<void> };
    if (setSinkId === undefined) throw new Error("this browser plays on the system's output only");
    await setSinkId.call(context, await deviceId("audiooutput", name));
}

/** The browser's id of the device of `kind` named `name`. */
async function deviceId(kind: MediaDeviceKind, name: string): Promise<string> {
    const found = (await navigator.mediaDevices.enumerateDevices())
        .find((device) => device.kind === kind && device.label === name);
    if (found === undefined) {
        const way = kind === "audioinput" ? "input" : "output";
        throw new Error(`there is no ${way} device called ${JSON.stringify(name)}`);
    }
    return found.deviceId;
}

/**
 * **The devices the browser names**, `[outputs, inputs]`: it names none
 * before the person let the page use one.
 */
async function devices(): Promise<[string[], string[]]> {
    const all = await navigator.mediaDevices?.enumerateDevices() ?? [];
    // the browser's own "default" entries are the ones no name asks for
    const named = (kind: MediaDeviceKind) => all
        .filter((d) => d.kind === kind && d.label !== "" && !["default", "communications"].includes(d.deviceId))
        .map((d) => d.label);
    return [named("audiooutput"), named("audioinput")];
}

/** The processor of `node` gave back what its thread had of the shared memory, or never will. */
function ended(node: AudioWorkletNode | undefined): Promise<void> {
    if (node === undefined) return Promise.resolve();
    return new Promise((resolve) => {
        const timer = setTimeout(resolve, 500);
        node.port.addEventListener("message", (e: MessageEvent<{ type?: string }>) => {
            if (e.data?.type !== "ended") return;
            clearTimeout(timer);
            resolve();
        });
        node.port.start();
        node.port.postMessage({ type: "end" });
    });
}

/**
 * **The application's engine on the output made for it**: an AudioWorkletNode
 * whose processor instantiates the module over the shared memory and
 * processes the engine at `engine` (`apps-worklet.ts`), into the context's
 * destination.
 */
function startEngine(
    module: WebAssembly.Module,
    memory: WebAssembly.Memory,
    engine: number,
    channels: number,
): void {
    if (playing === null) return;
    const { context } = playing;
    const node = new AudioWorkletNode(context, "clausters-apps", {
        // the microphone, once it is asked for: one channel is heard on both
        numberOfInputs: 1,
        channelCount: 2,
        channelCountMode: "explicit",
        channelInterpretation: "speakers",
        numberOfOutputs: 1,
        outputChannelCount: [channels],
        processorOptions: { module, memory, engine, channels, stack: THREAD_STACK },
    });
    node.connect(context.destination);
    output = { context, node };
    outputReady(output);
    for (const follower of [...followers]) follower(output);
    if (context.state === "suspended") context.resume().catch(() => {});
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

/** What the engine hears, once the browser gave it. */
let heard: MediaStream | null = null;

/** The microphone let go of, so the browser stops saying the page hears it. */
function closeInput(): void {
    for (const track of heard?.getTracks() ?? []) track.stop();
    heard = null;
}

/**
 * **The microphone, into the applications' engine**: asked of the browser when
 * a track is first armed or monitored, with none of the processing a call
 * wants, and what became of it answered to the engine with how late what is
 * played along with it is read.
 */
async function openInput(glue: HostGlue, channels: number, device: string): Promise<void> {
    const { apps_engine_inputs: answer } = glue as unknown as {
        apps_engine_inputs(channels: number, roundTrip: number): void;
    };
    try {
        const { context, node } = await appsOutput();
        const chosen = device === "" ? {} : { deviceId: { exact: await deviceId("audioinput", device) } };
        const stream = await navigator.mediaDevices.getUserMedia({
            audio: {
                ...chosen,
                channelCount: channels,
                echoCancellation: false,
                noiseSuppression: false,
                autoGainControl: false,
            },
        });
        if (node !== output?.node) {
            // booted again meanwhile, which asks for the input it wants
            for (const track of stream.getTracks()) track.stop();
            return;
        }
        closeInput();
        heard = stream;
        context.createMediaStreamSource(stream).connect(node);
        const read = (stream.getAudioTracks()[0]?.getSettings() as { latency?: number } | undefined)?.latency;
        answer(channels, context.baseLatency + outputLatency(context) + (read ?? 0));
    } catch (error) {
        console.warn(`clausters: no input for the applications: ${String(error)}`);
        answer(-1, 0);
    }
}
