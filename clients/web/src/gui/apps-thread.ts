/**
 * **One thread of an editing application in a page**: a worker that
 * instantiates the host's applications' build over the memory the page
 * shares, runs the one body it was made for, and ends.
 *
 * The page makes it (`apps.ts`) when the application spawns a thread (a
 * render, a take's reader): the message is the glue's URL, the compiled
 * module, the shared memory and the body's place in it, and the body runs on
 * a stack of the worker's own, on the same heap as the main thread's.
 *
 * @module
 */

import type { EngineExports } from "../engine/faust-link.ts";
import { faustLinker } from "./apps-faust.ts";

/** What the page hands a thread. */
interface ThreadStart {
    glue: string;
    module: WebAssembly.Module;
    memory: WebAssembly.Memory;
    body: number;
    stack: number;
    /** The thread's line to the page's file worker (`apps-files.ts`). */
    files: MessagePort;
    /** The thread's line to the page's engraver worker (`apps-engraver.ts`). */
    engraver: MessagePort;
}

const scope = globalThis as unknown as {
    onmessage: ((event: MessageEvent<ThreadStart>) => void) | null;
    close(): void;
};

/** A message to the page, which makes threads and holds the loop and the audio. */
const post = (message: unknown): void =>
    (globalThis as unknown as { postMessage(message: unknown): void }).postMessage(message);

scope.onmessage = async (event) => {
    const { glue, module, memory, body, stack, files, engraver } = event.data;
    // **A call into the page's storage waits here**: the request's address
    // goes to the file worker, and this thread sleeps on its state until the
    // worker answers, which a worker may do and the main thread may not.
    const doors = {
        file(request: number): void {
            files.postMessage(request);
            Atomics.wait(new Int32Array(memory.buffer), request >> 2, 0);
        },
        /** A call into the page's engraver, waited for as a file's is. */
        engrave(request: number): void {
            engraver.postMessage(request);
            Atomics.wait(new Int32Array(memory.buffer), request >> 2, 0);
        },
        /** A thread of its own, which only the page makes: answered as made. */
        spawn(name: string, body: number): boolean {
            post({ spawn: { name, body } });
            return true;
        },
        /** An application of host `host` has said something: the page wakes its loop. */
        said(host: number): void {
            post({ said: host });
        },
        /** The output its engine is to play on: `apps_engine_output` answers (`apps.ts`). */
        output(rate: number, period: number, channels: number, device: string, exact: boolean): void {
            post({ output: { rate, period, channels, device, exact } });
        },
        /** The engine's processing half, handed to the page for its worklet. */
        engine(engine: number, channels: number): void {
            post({ engine, channels });
        },
        /** The page's input, asked of the browser: `apps_engine_inputs` answers (`apps.ts`). */
        input(channels: number, device: string): void {
            post({ input: channels, device });
        },
        /** A Faust def for the page's compiler, which answers the host (`apps.ts`). */
        compileFaust(ticket: number, name: string, kind: string, def: string, cached: boolean): void {
            post({ faust: { ticket, name, kind, def, cached } });
        },
    };
    const host = await import(glue) as {
        initSync(options: {
            module: WebAssembly.Module;
            memory: WebAssembly.Memory;
            thread_stack_size: number;
        }): EngineExports & { __wbindgen_thread_destroy?: () => void };
        apps_thread_run(body: number): void;
    };
    const exports = host.initSync({ module, memory, thread_stack_size: stack });
    (globalThis as { __claustersApps?: unknown }).__claustersApps = {
        ...doors,
        linkFaust: faustLinker(exports, memory),
    };
    try {
        host.apps_thread_run(body);
    } finally {
        // the worker's stack and storage go back to the shared memory
        exports.__wbindgen_thread_destroy?.();
        scope.close();
    }
};
