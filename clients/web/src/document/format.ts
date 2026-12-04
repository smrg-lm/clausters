/**
 * The format's own numbers, and how a reader keeps what it does not know.
 *
 * Private: the names are `clausters/document`'s.
 *
 * @module
 */

/**
 * The version an unedited document and an unedited multitrack are at.
 *
 * The counter moves when the description changes, so an edit made against a
 * version the document has left behind is refused as stale rather than applied
 * blind.
 */
import { requireCore } from "../base/core.ts";
import { documentValue } from "../core/clausters_core_web.js";

export const FIRST_VERSION = 1;

/**
 * The document format this build writes -- the crate's `file::FORMAT`.
 *
 * It moves when a reader that does not know the new shape would read a file
 * **wrongly** -- never for an added field, which an older reader ignores and a
 * newer one defaults. **2** added a source whose samples are spans of other
 * sources, which is a tagged variant an older reader must fail on rather than
 * read as something else. **3** measures the multitrack in seconds where 2
 * measured it in beats, and states a tempo in beats per second; an older file is
 * migrated on reading (`DocumentFile.read`). **4** added a source that is a sequence
 * of events held in the file itself, a tagged variant for the reason 2 gives.
 * **5** names a sequence's curves as the multitrack names a track's --
 * `automation` where it said `lanes` and `expression` -- which an older reader
 * would drop without a word.
 *
 * A literal rather than a call into the core, deliberately: it is read when
 * the module is imported, before any `await loadCore()` could have run, and a
 * document file needs the core only when one is read or written. What keeps
 * the two in step instead is a **test** that asks the crate (`documentFormat`)
 * and compares -- which is the check that did not exist when this said 1 and
 * the crate had moved to 2.
 */
export const DOCUMENT_FORMAT = 5;

/** Whatever a newer writer wrote and this build has no field for. */
export type Extra = Record<string, unknown>;


/** Everything in `written` except the keys this build knows. */
export function unknownFields(written: Extra, ...known: string[]): Extra {
    const out: Extra = {};
    for (const [key, value] of Object.entries(written)) {
        if (!known.includes(key)) out[key] = value;
    }
    return out;
}

export function num(value: unknown, fallback = 0): number {
    return value === undefined || value === null ? fallback : Number(value);
}

/**
 * One value of the document through the crate (`documentValue`): read whole,
 * every field whose default is a value written out, or written with every
 * default left out. Throws naming what the crate refused.
 */
export function documentValueOf(direction: "read" | "write", kind: string, value: unknown): {
    value: Extra;
    unknown?: boolean;
} {
    return documentAnswer({ [direction]: kind, value }) as { value: Extra; unknown?: boolean };
}

/**
 * One request of the crate's door for a document's values
 * (`documentValue`), its answer parsed; throws naming what the crate refused.
 * @internal
 */
export function documentAnswer(request: Extra): Extra {
    requireCore("reading a value of the document");
    const answer = JSON.parse(documentValue(JSON.stringify(request))) as Extra;
    if ("error" in answer) throw new Error(`clausters: ${String(answer.error)}`);
    return answer;
}

/** `written` read by the crate, **whole**: nothing here defaults a field. */
export function readWhole(kind: string, written: unknown): Extra {
    return documentValueOf("read", kind, written).value;
}

/** `fields` written as the crate writes them: every default left out. */
export function writeValue(kind: string, fields: Extra): Extra {
    return documentValueOf("write", kind, fields).value;
}
