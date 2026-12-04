// A file by its path, wherever this client runs: the disk under node, the
// page's own storage (the origin private file system, `opfs`) in a tab.
//
// One door for both, because a path a caller names means the same thing to
// every verb that takes one -- `render`'s output, a `SoundFile`, a saved
// session -- and the server's `/buffer_allocRead` in a tab already reads that
// same storage.

import type { Connection } from "./connection.ts";
import { defaultLinks } from "./links.ts";
import * as opfs from "../engine/opfs.ts";

/** Whether this is node rather than a browser (a real `process.versions.node`). */
export function underNode(): boolean {
    const proc = (globalThis as { process?: { versions?: { node?: string } } }).process;
    return typeof proc?.versions?.node === "string";
}

/** The folder of the page's storage this program runs in: the one a worker's
 * starter left it (`links.ts`), or `null`, which is the storage's root. */
export function pageFolder(): string | null {
    return defaultLinks()?.folder ?? null;
}

/** `path` as the page's storage is asked for it. */
function stored(path: string): string {
    return pageFolder() === null ? path : absolutePath(path);
}

/**
 * `path` made absolute, its separators `/`: against the working directory
 * under node, and in a page against the folder it runs in
 * ({@link pageFolder}).
 */
export function absolutePath(path: string): string {
    let root = "";
    if (underNode()) {
        const windows = process.platform === "win32";
        const slashes = (p: string) => (windows ? p.replaceAll("\\", "/") : p);
        path = slashes(path);
        const drive = windows ? (/^[A-Za-z]:(?=\/)/.exec(path)?.[0] ?? null) : "";
        if (drive === null || !path.startsWith(`${drive}/`)) path = `${slashes(process.cwd())}/${path}`;
        root = windows ? (/^[A-Za-z]:/.exec(path)?.[0] ?? "") : "";
        path = path.slice(root.length);
    } else if (!path.startsWith("/")) {
        path = `${pageFolder() ?? ""}/${path}`;
    }
    const parts: string[] = [];
    for (const part of path.split("/")) {
        if (part === "..") parts.pop();
        else if (part !== "" && part !== ".") parts.push(part);
    }
    return `${root}/${parts.join("/")}`;
}

/** The folder of the file at `path`, an absolute one: `/` for one at the root. */
export function folderOf(path: string): string {
    return path.slice(0, path.lastIndexOf("/")) || "/";
}

/** `name` inside `folder`, whether or not that is the root. */
export function inFolder(folder: string, name: string): string {
    return `${folder.replace(/\/+$/, "")}/${name}`;
}

/** Whether two paths this program holds name one file, however each is
 * written. `null` names none. */
export function samePath(a: string | null | undefined, b: string | null | undefined): boolean {
    return typeof a === "string" && typeof b === "string" && absolutePath(a) === absolutePath(b);
}

/** Whether `host` is an address of this machine's own loopback. */
export function loopback(host: string): boolean {
    return host.toLowerCase() === "localhost" || host === "[::1]" || /^127(\.\d+){3}$/.test(host);
}

/**
 * `path` as a command over `connection` names it to the process at its other
 * end: what every command that names a file sends.
 *
 * A relative path is this program's, so a process that has its files gets it
 * absolute, whatever folder it was started in. One on another machine gets it
 * as typed, a path of its own disk, and so does an offline score, which is
 * rendered where it is run. In a page a relative path is read from the
 * storage's root, and is sent as typed too, but where the program runs in a
 * folder of it.
 */
export function sentPath(path: string, connection: Connection): string {
    return connection.sharesFiles?.() ? absolutePath(path) : String(path);
}

/** A file's bytes: from the disk under node, from the page's storage in a tab. */
export async function readFileAt(path: string): Promise<Uint8Array> {
    if (underNode()) {
        const { readFile } = await import("node:fs/promises");
        return new Uint8Array(await readFile(path));
    }
    return opfs.readFile(stored(path));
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
    await opfs.writeFile(stored(path), bytes);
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
    await opfs.makeDirectory(stored(path));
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
        return await opfs.stat(stored(path));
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
    return opfs.listDirectory(stored(path));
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
    await opfs.removeDirectory(stored(path), recursive);
}
