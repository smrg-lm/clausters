/**
 * **A Faust def linked into a thread of the editing applications**: the same
 * link a page's engine makes (`engine/faust-link.ts`), into the instance of
 * the thread that asks.
 *
 * The applications' build is one instance per thread over one shared memory,
 * and a function table is an instance's own, so a def is linked once in each
 * thread that calls it: the application's, which makes a node, and the
 * worklet's, which plays it. Which module, and when, is the host's
 * (`clausters::faust::shared`).
 *
 * @module
 */

import { type EngineExports, linkFaustModule } from "../engine/faust-link.ts";

/**
 * **The thread's door for the host**, over its instance's `exports`: links
 * `module`, writes where its `compute` and its `init` landed in the two words at
 * `slots`, and answers why not when it could not.
 */
export function faustLinker(
    exports: EngineExports,
    memory: WebAssembly.Memory,
): (module: Uint8Array, slots: number) => string | undefined {
    // the table holds the functions, and the instance is what owns them
    const linked: WebAssembly.Instance[] = [];
    return (module, slots) => {
        try {
            // a copy: a module is compiled from no view of shared memory
            const { instance, compute, init } = linkFaustModule({ ...exports, memory }, module.slice());
            linked.push(instance);
            new Uint32Array(memory.buffer, slots, 2).set([compute, init]);
            return undefined;
        } catch (error) {
            return String(error);
        }
    };
}
