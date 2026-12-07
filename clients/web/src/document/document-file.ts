/**
 * The document file: what every application's file holds, and its source table.
 *
 * Private: the names are `clausters/document`'s.
 *
 * @module
 */

import { DOCUMENT_FORMAT } from "./format.ts";
import { absolutePath, folderOf, inFolder, listDirectoryAt, makeDirectoryAt, readFileAt, writeFileAt } from "../base/files.ts";
import { _projectOfFile, type Project } from "../project.ts";
import { EventSequence } from "../seq/sequence.ts";

import { type Extra, documentAnswer, num, readWhole, unknownFields, writeValue } from "./format.ts";


/** A file's text, where `base/files.ts` keeps files. */
async function readText(path: string): Promise<string> {
    return new TextDecoder().decode(await readFileAt(path));
}

/** Writes a file's text where {@link readText} reads it. */
async function writeText(path: string, text: string): Promise<void> {
    await writeFileAt(path, new TextEncoder().encode(text));
}

// ---- the document file, and where its samples are ----
//
// Lifted out of `form/document.ts` rather than written again. What was worth
// keeping there was never the element-to-node conversion -- that is form's
// vocabulary and goes with it -- but this: a source table that says where
// samples are, a frozen reference for one this page does not hold, and a file
// that knows what it is missing. None of it was ever about form's primitives.

/**
 * One entry in a file's source table: where samples are, how long they live,
 * and what shape they have.
 *
 * The two fields a naive format leaves out and then cannot add are here:
 * `provenance`, a reference to whatever produced the samples, carried opaquely
 * so re-generating stays possible *without the document knowing how*; and
 * `editing`, a destructive edit that has not been confirmed -- a save never
 * blocks on a confirmation, so a saved file has to be able to say *this is a
 * working copy of that, and the person has not decided yet*.
 */
export class Source {
    /**
     * `{at: "file", path}`, `{at: "volatile"}` or `{at: "events"}` (the events
     * are {@link Source.sequence}). A relative path is resolved
     * against the file's own folder, which is what makes a folder
     * movable; an absolute one names the user's own file, which a save must
     * never copy or rewrite.
     */
    location: Extra;
    /**
     * `"external"` (the user's own file), `"session"` (saved beside the
     * document) or `"temporary"` (a working copy that dies with the edit).
     */
    lifetime: string;
    /** Which generation of the content this is -- bumped by a destructive edit. */
    generation: number;
    channels?: number;
    frames?: number;
    /** Carried, never acted on: resampling is an edit. */
    sampleRate?: number;
    provenance?: unknown;
    /** `{from, confirmed}` while a destructive edit is open over these samples. */
    editing?: Extra;
    extra: Extra;
    /**
     * **The events, when the source is a sequence of them**: the
     * `EventSequence` itself, held rather than copied, so what an editor does
     * to it is what the next save writes.
     */
    sequence?: EventSequence;

    constructor(fields: {
        location: Extra;
        lifetime?: string;
        generation?: number;
        channels?: number;
        frames?: number;
        sampleRate?: number;
        provenance?: unknown;
        editing?: Extra;
        extra?: Extra;
        sequence?: EventSequence;
    }) {
        this.location = fields.location;
        this.lifetime = fields.lifetime ?? "session";
        this.generation = fields.generation ?? 0;
        this.channels = fields.channels;
        this.frames = fields.frames;
        this.sampleRate = fields.sampleRate;
        this.provenance = fields.provenance;
        this.editing = fields.editing;
        this.extra = fields.extra ?? {};
        this.sequence = fields.sequence;
    }

    /** Samples in a file. */
    static file(path: string, lifetime = "session"): Source {
        return new Source({ location: { at: "file", path }, lifetime });
    }

    /**
     * Samples that have not been written down. A file may hold one, because
     * saving must not be blocked by it, but a reader that finds one knows the
     * samples are not there and opens that element unresolved rather than
     * pretending.
     */
    static volatile(lifetime = "session"): Source {
        return new Source({ location: { at: "volatile" }, lifetime });
    }

    /**
     * A sequence of events -- an `EventSequence` -- held in the document file
     * itself. A region over it is a window onto its beats (in seconds, through
     * its tempo map), and it draws the notes.
     */
    static events(sequence: EventSequence, lifetime = "session"): Source {
        return new Source({ location: { at: "events" }, lifetime, sequence });
    }

    /** Its shape, for a caller that knows it. */
    shaped(channels: number, frames: number, sampleRate: number): Source {
        this.channels = channels;
        this.frames = frames;
        this.sampleRate = sampleRate;
        return this;
    }

    /** Where the file is, when the samples are in one. */
    get path(): string | undefined {
        if (this.location.at !== "file") return undefined;
        return (this.location.path as string) || undefined;
    }

    /**
     * Whether the samples are somewhere a reader could find them. A sequence
     * is in the file itself, so it always is.
     */
    get isResolvable(): boolean {
        return this.sequence !== undefined || this.path !== undefined;
    }

    /** Whether a destructive edit is open and undecided over these samples. */
    get isBeingEdited(): boolean {
        return Boolean(this.editing) && !this.editing!.confirmed;
    }

    write(): Extra {
        return writeValue("source", {
            ...this.extra,
            location:
                this.sequence === undefined
                    ? this.location
                    : { at: "events", sequence: this.sequence.data() },
            lifetime: this.lifetime,
            generation: this.generation,
            channels: this.channels,
            frames: this.frames,
            sample_rate: this.sampleRate,
            provenance: this.provenance,
            editing: this.editing,
        });
    }

    static read(written: Extra): Source {
        return Source.ofWhole(readWhole("source", written));
    }

    /** A source from what the crate read, whole. @internal */
    static ofWhole(whole: Extra): Source {
        const { sequence, ...location } = whole.location as Extra;
        return new Source({
            location,
            sequence: location.at === "events" ? EventSequence.fromData(sequence as Extra) : undefined,
            lifetime: String(whole.lifetime),
            generation: num(whole.generation),
            channels: whole.channels as number | undefined,
            frames: whole.frames as number | undefined,
            sampleRate: whole.sample_rate as number | undefined,
            provenance: whole.provenance,
            editing: whole.editing as Extra | undefined,
            extra: unknownFields(whole, "location", "lifetime", "generation", "channels",
                        "frames", "sample_rate", "provenance", "editing"),
        });
    }
}

/**
 * A source a document file names and this page does not hold.
 *
 * Reading a file written elsewhere -- or written here before a buffer was
 * allocated -- gives a reference and not an object. Rather than losing it, a
 * region's window holds this: the same `bufnum` a real buffer answers with, plus
 * what the table said about where the samples are and what shape they have, so
 * a re-save keeps every location it was given.
 *
 * Without it, a multitrack opened with no way to read its files would be written
 * back with every source marked volatile, which is a format that loses its own
 * contents on the second save.
 */
export class FrozenSource {
    bufnum: number;
    lifetime = "session";
    generation = 0;
    path?: string;
    frames = 0;
    channels = 0;
    sampleRate = 0;

    constructor(id: number, entry?: Source) {
        this.bufnum = id;
        this.locate(entry);
    }

    /** Take where and what this source is from a file's table entry. */
    locate(entry?: Source): void {
        if (!entry) return;
        this.path = entry.path;
        this.lifetime = entry.lifetime;
        this.generation = entry.generation;
        this.frames = entry.frames ?? 0;
        this.channels = entry.channels ?? 0;
        this.sampleRate = entry.sampleRate ?? 0;
    }
}

/** What the envelope names; every other top-level field is the contents'. */
const ENVELOPE = ["format", "metadata", "document", "sources", "provenance"];

/**
 * **A document file**: what every application's file holds, whatever the
 * application keeps in it (mirrors `clausters_document::file::DocumentFile`).
 *
 * The format, the application the file belongs to, the general tree, the table
 * that says where each source's samples are and what produced the whole are
 * the same for every application; what one application keeps beside them is
 * its own and stays in {@link DocumentFile.contents}, as written, for that
 * application to read. The multitrack's is `MultitrackFile`
 * (`gui.editing`), which adds its tracks, its windows' views and where a pass
 * ends over this envelope; another application with a file adds its own the
 * same way, rather than a second format.
 *
 * It is not the client's `Session`, which holds a running server, a clock and
 * a GUI host. This one is a **file**, and its name says so.
 */
export class DocumentFile {
    /**
     * The format version this build writes -- {@link DOCUMENT_FORMAT}, the
     * crate's `file::FORMAT`. A file **read** in an older format is
     * migrated to this one first ({@link DocumentFile.read}), since its numbers
     * are read differently: format 2 placed the multitrack in beats.
     */
    format = DOCUMENT_FORMAT;
    /**
     * What the file says about itself: `{ application: ... }`, the application
     * it belongs to. A file written before it was named belongs to the
     * multitrack.
     */
    metadata: Extra = {};
    /** The general tree, for what no application's contents hold. */
    document?: Extra;
    /** Where each source is, keyed by source id. */
    sources = new Map<number, Source>();
    /**
     * What produced the file as a whole -- the scripts behind it -- carried
     * opaquely.
     */
    provenance?: unknown;
    /**
     * **What the application keeps**, and the fields a newer writer wrote:
     * every top-level field the envelope does not name, as written. The
     * application the file belongs to reads its own out of it; the rest is
     * carried.
     */
    contents: Extra = {};
    /**
     * Where this file was opened from or last saved to, or `null`. Not
     * written into it: where a file is says nothing about its contents.
     */
    path: string | null = null;

    /** Whether the file belongs to `application`. */
    belongsTo(application: string): boolean {
        return this.metadata.application === application;
    }

    /**
     * A document file read from `path`, remembering where it came from:
     * an application reads relative paths against that file's folder (`edit`),
     * and {@link DocumentFile.save} writes back to it. Called on a subclass, it
     * reads that application's file.
     *
     * The path is on the filesystem `Buffer.read` names -- the disk under node,
     * and the page's own storage (`opfs`) in a tab.
     */
    static async open<T extends DocumentFile>(this: new () => T, path: string): Promise<T> {
        const read = (this as unknown as { read(written: Extra): T }).read;
        const file = read.call(this, JSON.parse(await readText(path)) as Extra);
        file.path = path;
        return file;
    }

    /**
     * Writes it to `path`, or back to the file it was opened from or
     * last saved to, and answers where it went. Rejects when there is no `path`
     * and the file was never opened or saved.
     *
     * **A sequence is saved as a file**, as a window's save saves it: one of a
     * MIDI format is written into the file's folder, under `sequences/`,
     * and the table names the file -- unless it was opened from a file
     * ({@link EventSequence.open}) and not edited since, when the table names
     * that file and nothing is written; a file the user keeps outside the
     * file's folder is never written over. In a project ({@link Project}) the
     * folder is the project's, and every file of the project but the ones in
     * its `sequences/` is the user's. One of the `events` format that was opened
     * from no file stays inside, whole.
     */
    async save(path?: string): Promise<string> {
        const target = path ?? this.path;
        if (target === null) {
            throw new Error("clausters: this file has nowhere to save to: give it a path");
        }
        let written = this.write();
        const held = [...this.sources].filter(([, source]) => source.sequence !== undefined);
        const folder = folderOf(absolutePath(target));
        // the folder its relative paths are read from until now
        const was = this.path === null ? null : folderOf(absolutePath(this.path));
        if (held.length > 0 || (was !== null && was !== folder)) {
            const project = await _projectOfFile(target);
            const read: Record<string, unknown> = {};
            for (const [id, source] of held) {
                const opened = (source.sequence as EventSequence).opened;
                if (opened !== null) read[String(id)] = opened;
            }
            const under = inFolder(project ?? folder, "sequences");
            const taken = (await listDirectoryAt(under)).map((name) => inFolder(under, name));
            const answer = documentAnswer({
                sequence_files: { file: written, folder, project, from: was, read, taken },
            }).value as { file: Extra; write: { source: number; path: string }[] };
            const sequences = new Map(held.map(([id, source]) => [id, source.sequence as EventSequence]));
            for (const file of answer.write) {
                const sequence = sequences.get(file.source);
                if (sequence === undefined) continue;
                await makeDirectoryAt(folderOf(file.path));
                await sequence.save(file.path);
            }
            written = answer.file;
            const table = written.sources as Record<string, { location: Extra }>;
            for (const [id, source] of this.sources) {
                const location = table[String(id)].location;
                if (location.at === "file") source.location = { ...location };
            }
        }
        await writeText(target, JSON.stringify(written, null, 1));
        this.path = target;
        return target;
    }

    /** The source a reference names, if the table has it. */
    source(id: number): Source | undefined {
        return this.sources.get(id);
    }

    /**
     * The sources that are sequences of events: source id -> `EventSequence`,
     * the handles the table holds.
     */
    sequences(): Map<number, EventSequence> {
        const out = new Map<number, EventSequence>();
        for (const [id, source] of this.sources) {
            if (source.sequence !== undefined) out.set(id, source.sequence);
        }
        return out;
    }

    /**
     * Sources whose samples are not written down anywhere -- what a save
     * consults before promising the file is complete.
     */
    volatile(): number[] {
        return [...this.sources.entries()]
            .filter(([, source]) => !source.isResolvable)
            .map(([id]) => id)
            .sort((a, b) => a - b);
    }

    /** Sources with a destructive edit still open and undecided. */
    openEdits(): number[] {
        return [...this.sources.entries()]
            .filter(([, source]) => source.isBeingEdited)
            .map(([id]) => id)
            .sort((a, b) => a - b);
    }

    /**
     * Promotes a temporary working copy to one saved beside the document,
     * **leaving the edit open**. What a save mid-edit does: auto-confirming
     * would turn a save into an edit, and refusing until the edit is settled
     * would make the safest habit in the program the one that is blocked.
     */
    promote(id: number): boolean {
        const source = this.sources.get(id);
        if (!source || source.lifetime !== "temporary") return false;
        source.lifetime = "session";
        return true;
    }

    /**
     * Confirms the edit open over a source: the working copy becomes the
     * samples, and there is nothing left undecided about it.
     */
    confirm(id: number): boolean {
        const source = this.sources.get(id);
        if (!source || !source.editing) return false;
        source.editing = { ...source.editing, confirmed: true };
        return true;
    }

    /**
     * What the application writes into the envelope: nothing, for the
     * envelope alone. An application's file answers its own fields.
     */
    protected writtenContents(): Extra {
        return {};
    }

    /**
     * Takes the application's own fields out of {@link DocumentFile.contents}
     * after a read. Nothing, for the envelope alone.
     */
    protected readContents(): void {}

    /** The file as the crate's JSON, written by the crate. */
    write(): Extra {
        const sources: Extra = {};
        for (const [id, source] of this.sources) sources[String(id)] = source.write();
        const out: Extra = {
            ...this.contents,
            ...this.writtenContents(),
            format: this.format,
            metadata: { ...this.metadata },
            sources,
            provenance: this.provenance,
        };
        if (this.document !== undefined) out.document = this.document;
        return writeValue("file", out);
    }

    /**
     * A document file from the crate's JSON, migrated first when it was written
     * in an older format. Called on a subclass, it reads that application's
     * file, which refuses one another application's metadata names.
     *
     * The reading is the crate's (`documentValue`), its migration included, so
     * an old file opens the same here, in the Python client and in the GUI
     * host.
     */
    static read<T extends DocumentFile>(this: new () => T, written: Extra): T {
        const whole = readWhole("file", written);
        const file = new this();
        file.format = num(whole.format);
        file.metadata = { ...(whole.metadata as Extra) };
        if (whole.document !== undefined) file.document = whole.document as Extra;
        for (const [id, entry] of Object.entries(whole.sources as Extra)) {
            file.sources.set(Number(id), Source.ofWhole(entry as Extra));
        }
        if (whole.provenance !== undefined) file.provenance = whole.provenance;
        file.contents = unknownFields(whole, ...ENVELOPE);
        file.readContents();
        return file;
    }
}
