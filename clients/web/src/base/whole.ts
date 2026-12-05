// A file of the disk, written whole or not at all, under node: what is written
// goes to a temporary sibling, which takes the file's name once it is all
// there. The rule the applications write by
// (`clausters_core::platform::files::Whole`), where this client writes a file
// itself. In a page the storage's own writable stream keeps it
// (`../engine/opfs.ts`).

/** **Where a file is written** until it is whole. */
export interface Place {
    /** The path to write: the temporary sibling, there and empty, or the file
     *  itself where it can only be written in place. */
    at: string;
    /** The file takes its name, once what was written is closed. */
    finish(): Promise<void>;
    /** It does not: what was at the path is as it was. */
    drop(): Promise<void>;
}

let count = 0;

/**
 * **Where the file that will be at `path` is written.** A link is followed and
 * stays a link, the permissions of a file replaced are kept, and one that may
 * not be written is refused. Something other than a file (a device, a pipe),
 * and a file in a folder that takes no new one, are written in place.
 */
export async function placeFor(path: string): Promise<Place> {
    const fs = await import("node:fs/promises");
    const { basename, dirname, join } = await import("node:path");
    const inPlace = (at: string): Place => ({ at, finish: async () => {}, drop: async () => {} });
    const linked = await fs.lstat(path).catch(() => null);
    const there = await fs.stat(path).catch(() => null);
    // a link to nothing yet: what it names is made through it
    if (linked !== null && there === null) return inPlace(path);
    if (there !== null && !there.isFile()) return inPlace(path);
    const target = there === null ? path : await fs.realpath(path);
    if (there !== null) await (await fs.open(target, "r+")).close();
    const at = join(dirname(target), `.${basename(target).slice(0, 60)}.${process.pid}.${count++}.tmp`);
    try {
        await (await fs.open(at, "wx")).close();
        if (there !== null) await fs.chmod(at, there.mode).catch(() => {});
    } catch (error) {
        const { code, message } = error as NodeJS.ErrnoException;
        // only a folder that takes no file: on a full disk, writing in place
        // would empty the file and then fail
        if (there !== null && (code === "EACCES" || code === "EPERM")) return inPlace(target);
        throw Object.assign(new Error(message.replace(at, path)), { code });
    }
    const drop = () => fs.rm(at, { force: true });
    return {
        at,
        drop,
        async finish() {
            try {
                if (there !== null) {
                    // on the disk before it replaces what is there
                    const file = await fs.open(at, "r+");
                    await file.sync().finally(() => file.close());
                }
                await fs.rename(at, target);
            } catch (error) {
                await drop();
                throw error;
            }
        },
    };
}
