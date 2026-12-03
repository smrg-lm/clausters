// A file by its path, wherever this client runs: the disk under node, the
// page's own storage (the origin private file system, `opfs`) in a tab.
//
// One door for both, because a path a caller names means the same thing to
// every verb that takes one -- `render`'s output, a `SoundFile`, a saved
// session -- and the server's `/buffer_allocRead` in a tab already reads that
// same storage.

import * as opfs from "../engine/opfs.ts";

/** Whether this is node rather than a browser (a real `process.versions.node`). */
export function underNode(): boolean {
    const proc = (globalThis as { process?: { versions?: { node?: string } } }).process;
    return typeof proc?.versions?.node === "string";
}

/** A file's bytes: from the disk under node, from the page's storage in a tab. */
export async function readFileAt(path: string): Promise<Uint8Array> {
    if (underNode()) {
        const { readFile } = await import("node:fs/promises");
        return new Uint8Array(await readFile(path));
    }
    return opfs.readFile(path);
}

/**
 * Writes a file's bytes where {@link readFileAt} reads them. A directory that
 * is not there refuses the write, on the disk and in the page's storage alike:
 * {@link makeDirectoryAt} makes one.
 */
export async function writeFileAt(path: string, bytes: Uint8Array<ArrayBuffer>): Promise<void> {
    if (underNode()) {
        const { writeFile } = await import("node:fs/promises");
        await writeFile(path, bytes);
        return;
    }
    await opfs.writeFile(path, bytes);
}

/**
 * **Makes directory `path`** and every one above it where {@link readFileAt}
 * reads: on the disk under node, in the page's storage in a tab.
 */
export async function makeDirectoryAt(path: string): Promise<void> {
    if (underNode()) {
        const { mkdir } = await import("node:fs/promises");
        await mkdir(path, { recursive: true });
        return;
    }
    await opfs.makeDirectory(path);
}

/**
 * **A file as it is**, where {@link readFileAt} reads it: when it was last
 * modified, in milliseconds since the epoch, and its size in bytes -- or
 * `null` for one that is not there.
 */
export async function statAt(path: string): Promise<{ modified: number; size: number } | null> {
    try {
        if (underNode()) {
            const { stat } = await import("node:fs/promises");
            const st = await stat(path);
            return { modified: st.mtimeMs, size: st.size };
        }
        return await opfs.stat(path);
    } catch {
        return null;
    }
}

/**
 * **The names directory `path` holds**, where {@link readFileAt} reads: none
 * for a directory that is not there.
 */
export async function listDirectoryAt(path: string): Promise<string[]> {
    if (underNode()) {
        const { readdir } = await import("node:fs/promises");
        try {
            return await readdir(path);
        } catch {
            return [];
        }
    }
    return opfs.listDirectory(path);
}

/**
 * **Removes directory `path`**: with `recursive`, and what it holds; without,
 * only when it is empty -- one that still holds something is left as it is.
 */
export async function removeDirectoryAt(path: string, { recursive = false } = {}): Promise<void> {
    if (underNode()) {
        const { rm, rmdir } = await import("node:fs/promises");
        try {
            if (recursive) await rm(path, { recursive: true, force: true });
            else await rmdir(path);
        } catch {
            // not empty, or not there
        }
        return;
    }
    await opfs.removeDirectory(path, recursive);
}
