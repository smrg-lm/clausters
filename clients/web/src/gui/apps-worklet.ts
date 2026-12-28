/**
 * **The engine of an editing application, in the page's AudioWorklet**: the
 * processing half of the engine the application holds, run block by block
 * on the worklet's own thread over the memory the page shares.
 *
 * The page makes it (`apps.ts`) when the application opens its engine: the
 * options are the compiled module, the shared memory and the engine's place
 * in it. The constructor instantiates the module over that memory, and each
 * render quantum is the engine's blocks, processed in place
 * (`apps_engine_process`) and copied out of the memory into the channels.
 * Commands reach the engine through its lock-free FIFOs in the same memory,
 * and so do the Faust modules it links, so nothing crosses the worklet's port
 * but a clock read.
 *
 * @module
 */

import "../engine/worklet-shim.ts";
import type { EngineExports } from "../engine/faust-link.ts";
import { faustLinker } from "./apps-faust.ts";
import {
    apps_engine_block,
    apps_engine_clock,
    apps_engine_epoch,
    apps_engine_feed,
    apps_engine_input,
    apps_engine_process,
    initSync,
} from "../gui-host-apps/clausters_gui.js";

/** What the page hands the processor. */
interface EngineStart {
    module: WebAssembly.Module;
    memory: WebAssembly.Memory;
    engine: number;
    channels: number;
    stack: number;
}

class AppsEngineProcessor extends AudioWorkletProcessor {
    private readonly memory: WebAssembly.Memory;
    private readonly engine: number;
    private readonly channels: number;
    private readonly block: number;
    /** Whether its engine was closed, another taking its place. */
    private gone = false;
    /** The block's samples, viewed where the engine writes them. */
    private view: Float32Array | null = null;
    /** The block read at the input, viewed where the engine reads it. */
    private heard: Float32Array | null = null;

    constructor(options: { processorOptions: EngineStart }) {
        super();
        const { module, memory, engine, channels, stack } = options.processorOptions;
        const exports = initSync({ module, memory, thread_stack_size: stack } as never);
        // a def the application sends is linked here too, when it first plays
        (globalThis as { __claustersApps?: unknown }).__claustersApps = {
            linkFaust: faustLinker(exports as unknown as EngineExports, memory),
        };
        this.memory = memory;
        this.engine = engine;
        this.channels = channels;
        this.block = apps_engine_block();
        // **the engine's clock against the context's frame counter**, read in
        // the same instant between two quanta, as the page's engine answers
        // a clock anchor (`engine/worklet.ts`)
        this.port.onmessage = (e: MessageEvent<{ type?: string }>) => {
            if (e.data?.type === "end") {
                // the page closes this thread's context: its stack and its
                // storage go back to the shared memory
                this.gone = true;
                (exports as { __wbindgen_thread_destroy?: () => void }).__wbindgen_thread_destroy?.();
                this.port.postMessage({ type: "ended" });
                return;
            }
            if (e.data?.type !== "clock" || this.gone) return;
            this.port.postMessage({
                type: "clock",
                clock: apps_engine_clock(this.engine),
                frame: currentFrame,
                epoch: apps_engine_epoch(),
            });
        };
    }

    /** `size` samples at `ptr`, `held` where it still views them: made again only when the memory grew under it. */
    private viewed(held: Float32Array | null, ptr: number, size: number): Float32Array {
        if (held !== null && held.buffer === this.memory.buffer && held.byteOffset === ptr) return held;
        return new Float32Array(this.memory.buffer, ptr, size);
    }

    /** The block of the input at `at`, handed to the engine: nothing until the page connects one. */
    private feed(input: Float32Array[], at: number): void {
        this.heard = this.viewed(this.heard, apps_engine_input(this.engine), this.block * 2);
        for (let c = 0; c < 2; c++) {
            const channel = input[Math.min(c, input.length - 1)]!;
            for (let i = 0; i < this.block; i++) this.heard[i * 2 + c] = channel[at + i] ?? 0;
        }
        apps_engine_feed(this.engine);
    }

    process(inputs: Float32Array[][], outputs: Float32Array[][]): boolean {
        if (this.gone) return false;
        const out = outputs[0];
        if (out === undefined || out.length === 0) return true;
        const frames = out[0]!.length;
        const input = inputs[0];
        for (let at = 0; at < frames; at += this.block) {
            if (input !== undefined && input.length > 0) this.feed(input, at);
            const ptr = apps_engine_process(this.engine);
            if (ptr === 0) {
                this.gone = true;
                return false;
            }
            const view = this.viewed(this.view, ptr, this.block * this.channels);
            this.view = view;
            for (let c = 0; c < out.length; c++) {
                const channel = out[c]!;
                const from = Math.min(c, this.channels - 1);
                for (let i = 0; i < this.block && at + i < frames; i++) {
                    channel[at + i] = view[i * this.channels + from]!;
                }
            }
        }
        return true;
    }
}

registerProcessor("clausters-apps", AppsEngineProcessor);
