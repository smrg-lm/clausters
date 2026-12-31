/**
 * **The files of an editing application in a page**: a worker that answers
 * the application's threads' calls into the origin's storage (OPFS).
 *
 * A thread of the application (`apps-thread.ts`) reads and writes files
 * synchronously, as natively, through `clausters_core::platform::files`: it writes a
 * request into the shared memory, posts its address here and waits on it.
 * This worker does the work with the storage's sync access handles, writes
 * the answer into the request and wakes the thread. A file is one sync
 * handle, shared by every thread that has it open, since the storage gives a
 * file one at a time; each thread keeps its own position on its side.
 *
 * The request's layout is `clausters_core::platform::files::Request`
 * (`../base/file-requests.ts`).
 *
 * @module
 */

import { EXISTS, FAILED, FileRequest, Refused, field, fileOp as enumOp } from "../base/file-requests.ts";
import { moveOver, syncAccess } from "../engine/opfs.ts";

/**
 * The prefix of a working folder's Web Lock, before the folder's name: what a
 * sweep reads to tell a folder some tab holds from one a closed tab left.
 */
const TAB_LOCK = "clausters-work:";

/**
 * **The file inside every working folder that says a tab made it**, the one
 * thing a sweep reads to take a folder at all: a folder somebody put under the
 * root has none, and stays. The native working folders carry the same one
 * (`crates/clausters-gui/src/host/workspace.rs`, `MARKER`).
 */
const MARKER = ".clausters-work";

/** What lets go of each working folder's lock, by its path. */
const releases = new Map<string, () => void>();

let memory: WebAssembly.Memory | null = null;

/** One file open, shared by every handle on it. */
interface Open {
    path: string;
    sync: FileSystemSyncAccessHandle;
    /** Whether `sync` writes, and so is the file's only one. */
    writes: boolean;
    refs: number;
    /** Written since it was last flushed. */
    written: boolean;
}

const byPath = new Map<string, Open>();
const byHandle = new Map<number, Open>();
let nextHandle = 1;

/** The `/`-separated path's parts, refusing a climb out of the root. */
function parts(path: string): string[] {
    const out = path.split("/").filter((p) => p.length > 0 && p !== ".");
    if (out.some((p) => p === "..")) throw new Refused(FAILED, `${path}: a path may not climb out of the root`);
    return out;
}

/** The directory `names` leads to, made on the way when `create`. */
async function directory(names: string[], create: boolean): Promise<FileSystemDirectoryHandle> {
    let dir = await navigator.storage.getDirectory();
    for (const name of names) dir = await dir.getDirectoryHandle(name, { create });
    return dir;
}

/** The directory holding `path`, and its own name. */
async function parent(path: string): Promise<[FileSystemDirectoryHandle, string]> {
    const names = parts(path);
    const name = names.pop();
    if (name === undefined) throw new Refused(FAILED, "an empty path names nothing");
    return [await directory(names, false), name];
}

/** A sync handle on `path`, shared when it is open already. */
async function openShared(path: string, create: boolean): Promise<number> {
    let open = byPath.get(path);
    if (open === undefined) {
        const [dir, name] = await parent(path);
        const file = await dir.getFileHandle(name, { create });
        open = { path, sync: await syncAccess(file, create), writes: create, refs: 0, written: false };
        byPath.set(path, open);
    }
    if (create) {
        await toWrite(open);
        open.sync.truncate(0);
    }
    open.refs += 1;
    const handle = nextHandle++;
    byHandle.set(handle, open);
    return handle;
}

/**
 * `open`'s handle made one that writes: a file is opened to be read, which
 * leaves it to every other reader, until something is written to it.
 */
async function toWrite(open: Open): Promise<void> {
    if (open.writes) return;
    const [dir, name] = await parent(open.path);
    const file = await dir.getFileHandle(name);
    open.sync.close();
    try {
        open.sync = await syncAccess(file, true);
        open.writes = true;
    } catch (error) {
        open.sync = await syncAccess(file, false);
        throw error;
    }
}

function held(handle: number): Open {
    const open = byHandle.get(handle);
    if (open === undefined) throw new Refused(FAILED, `no open file ${handle}`);
    return open;
}

/** Lets go of a file's sync handle, when one is held on `path`. */
function letGo(path: string): Open | undefined {
    const open = byPath.get(path);
    if (open !== undefined) {
        if (open.writes) open.sync.flush();
        open.sync.close();
        byPath.delete(path);
    }
    return open;
}

/** The entries of a directory, each by its name. */
function listing(dir: FileSystemDirectoryHandle): AsyncIterable<[string, FileSystemHandle]> {
    return (dir as unknown as { entries(): AsyncIterable<[string, FileSystemHandle]> }).entries();
}

/** `lines` written into the request where they fit, and how long they are. */
function listed(request: FileRequest, lines: string): number {
    const encoded = new TextEncoder().encode(lines);
    if (encoded.length <= request.u32(field.len)) request.buffer.set(encoded);
    return encoded.length;
}

/** One request carried out: what goes in `result`, and the rest written. */
async function carry(request: FileRequest): Promise<number> {
    const { op, path } = request;
    switch (op) {
        case enumOp.open:
            return openShared(path, false);
        case enumOp.create:
            return openShared(path, true);
        case enumOp.read: {
            const open = held(request.u32(field.handle));
            return open.sync.read(request.buffer, { at: request.f64(field.at) });
        }
        case enumOp.write: {
            const open = held(request.u32(field.handle));
            await toWrite(open);
            open.written = true;
            return open.sync.write(request.buffer, { at: request.f64(field.at) });
        }
        case enumOp.len:
            return held(request.u32(field.handle)).sync.getSize();
        case enumOp.close: {
            const handle = request.u32(field.handle);
            const open = byHandle.get(handle);
            byHandle.delete(handle);
            if (open !== undefined && --open.refs === 0 && byPath.get(open.path) === open) {
                letGo(open.path);
            } else if (open?.written && byPath.get(open.path) === open) {
                // **what was written is in the storage once its writer closes
                // it**, whoever else has it open: a script of the page reads
                // the storage and not this handle
                open.sync.flush();
                open.written = false;
            }
            return 0;
        }
        case enumOp.rename: {
            const target = request.path2;
            const [from, name] = await parent(path);
            const [to, toName] = await parent(target);
            const file = await from.getFileHandle(name);
            // a file open is moved closed, and opened again where it went
            const open = letGo(path);
            if (parts(path).join("/") !== parts(target).join("/")) letGo(target);
            await moveOver(file, to, toName);
            if (open !== undefined && open.refs > 0) {
                open.sync = await syncAccess(await to.getFileHandle(toName), open.writes);
                open.path = target;
                byPath.set(target, open);
            }
            return 0;
        }
        case enumOp.removeFile: {
            letGo(path);
            const [dir, name] = await parent(path);
            await dir.getFileHandle(name);
            await dir.removeEntry(name);
            return 0;
        }
        case enumOp.removeDir:
        case enumOp.removeDirAll: {
            const recursive = op === enumOp.removeDirAll;
            for (const held of [...byPath.keys()]) {
                if (held === path || held.startsWith(`${path}/`)) letGo(held);
            }
            const [dir, name] = await parent(path);
            await dir.getDirectoryHandle(name);
            await dir.removeEntry(name, { recursive });
            return 0;
        }
        case enumOp.createDir: {
            const [dir, name] = await parent(path);
            try {
                await dir.getDirectoryHandle(name);
                throw new Refused(EXISTS, `${path}: already there`);
            } catch (error) {
                if (error instanceof Refused) throw error;
            }
            await dir.getDirectoryHandle(name, { create: true });
            return 0;
        }
        case enumOp.createDirAll:
            await directory(parts(path), true);
            return 0;
        case enumOp.metadata: {
            const [dir, name] = await parent(path);
            try {
                // **the date is the storage's, whoever has the file open**:
                // what is kept of a file is kept by its date, and a file that
                // is only read is the file it was. Its length is its open
                // handle's, which may hold what is not flushed yet
                const file = await (await dir.getFileHandle(name)).getFile();
                request.setF64(field.modified, file.lastModified);
                return byPath.get(path)?.sync.getSize() ?? file.size;
            } catch (error) {
                if ((error as { name?: string })?.name !== "TypeMismatchError") throw error;
                await dir.getDirectoryHandle(name);
                request.setU32(field.isDir, 1);
                return 0;
            }
        }
        case enumOp.readDir: {
            const dir = await directory(parts(path), false);
            let lines = "";
            for await (const [name, handle] of listing(dir)) {
                lines += `${handle.kind === "directory" ? "d" : "f"} ${name}\n`;
            }
            return listed(request, lines);
        }
        case enumOp.holdNew: {
            // a folder of this tab's, held by a lock the browser lets go of
            // however the tab goes
            const name = request.path2;
            const leaf = `${name}-${crypto.randomUUID().slice(0, 13)}`;
            const folder = `${parts(path).join("/")}/${leaf}`;
            await new Promise<void>((granted) => {
                void navigator.locks.request(TAB_LOCK + leaf, () => {
                    granted();
                    return new Promise<void>((done) => releases.set(folder, done));
                });
            });
            const made = await directory(parts(folder), true);
            // the folder's claim to be a tab's, before anything is written in it
            await made.getFileHandle(MARKER, { create: true });
            const encoded = new TextEncoder().encode(folder);
            const room = request.buffer;
            room.set(encoded.subarray(0, room.length));
            return encoded.length;
        }
        case enumOp.release: {
            const folder = parts(path).join("/");
            releases.get(folder)?.();
            releases.delete(folder);
            return 0;
        }
        case enumOp.unheld: {
            // every working folder no tab holds or waits for, and only a
            // working folder: one with the marker a tab put in it. Which of
            // them a sweep removes is the application's to say
            const state = await navigator.locks.query();
            const held = new Set([...(state.held ?? []), ...(state.pending ?? [])].map((l) => l.name));
            let dir: FileSystemDirectoryHandle;
            try {
                dir = await directory(parts(path), false);
            } catch {
                return 0;
            }
            let lines = "";
            for await (const [name, handle] of listing(dir)) {
                if (handle.kind !== "directory" || held.has(TAB_LOCK + name)) continue;
                try {
                    await (handle as FileSystemDirectoryHandle).getFileHandle(MARKER);
                    lines += `d ${name}\n`;
                } catch {
                    // not a working folder: somebody else's, left alone
                }
            }
            return listed(request, lines);
        }
        default:
            throw new Refused(FAILED, `no file call ${op}`);
    }
}

/** **Answers the request at `at`**, and wakes the thread waiting on it. */
async function answer(at: number): Promise<void> {
    const request = new FileRequest(memory as WebAssembly.Memory, at);
    try {
        request.answer(await carry(request));
    } catch (error) {
        request.answer({ error });
    }
}

/**
 * The requests are answered one at a time, in the order they came: a file a
 * thread writes and another then reads is written by then.
 */
let queue: Promise<void> = Promise.resolve();

const scope = globalThis as unknown as {
    onmessage: ((event: MessageEvent<{ memory?: WebAssembly.Memory; port?: MessagePort }>) => void) | null;
};

scope.onmessage = (event) => {
    if (event.data.memory !== undefined) memory = event.data.memory;
    const port = event.data.port;
    if (port !== undefined) {
        port.onmessage = (request: MessageEvent<number>) => {
            queue = queue.then(() => answer(request.data));
        };
    }
};
