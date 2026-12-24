/**
 * Counting: the tempo and the meter, for the editors whose window counts beats
 * (mirrors `clausters/gui/editing/counting.py`).
 *
 * {@link Counting} is a **capability**, as `Marking` is: a multitrack
 * and a sequence are read against a tempo and a meter, so their editors take
 * it, and an audio editor's take has neither. What each verb does to the map
 * is the document's rule, one for both.
 *
 * A place is a **beat**, a quarter note, and a tempo is in **beats a second**,
 * as everywhere in the client; the window's panel (View > Tempo and meter)
 * shows it in beats a minute.
 *
 * @module
 */

import { composed } from "./marking.ts";

/** What an editor that counts answers: one verb of its window, with what it is given. */
export interface Counts {
    /** Performs `verb` on the window with `args` named. @internal */
    verbWith(verb: string, args: Record<string, unknown>): Promise<boolean>;
}

/**
 * The tempo and the meter of an editor's structure, the verbs of its panel.
 * Composed into an editor, as the reference client's mixin is; never used
 * alone. Each is one edit, and answers whether anything changed.
 */
export class Counting {
    /**
     * **A tempo from `beat` on**, in beats a second: over the change that
     * stands there, or as one more; the position cursor's beat when none is
     * named. With `ramp` it goes gradually to the next change rather than
     * holding, and with `to` the change in force at `beat` is moved there.
     * What is left out is as it stands. On a multitrack the regions placed in
     * beats stay on theirs.
     */
    setTempo(this: Counts, tempo?: number, beat?: number, options: { ramp?: boolean; to?: number } = {}): Promise<boolean> {
        return this.verbWith("set_tempo", { tempo, beat, ramp: options.ramp, to: options.to });
    }

    /** **The tempo change in force at `beat` taken away**, the position cursor's when none is named: the one before it goes on. */
    removeTempo(this: Counts, beat?: number): Promise<boolean> {
        return this.verbWith("remove_tempo", { beat });
    }

    /**
     * **A meter of `beats` to a bar, each a `unit`** (`4` for a quarter), from
     * the bar that holds `beat` on, or the position cursor's; with `to`, the
     * change in force at `beat` is moved to the bar that holds it. The changes
     * after it stay on the bars they start. A sequence written as notation
     * refuses it: its meters are its page's.
     */
    setMeter(this: Counts, beats?: number, unit?: number, beat?: number, options: { to?: number } = {}): Promise<boolean> {
        return this.verbWith("set_meter", { beats, unit, beat, to: options.to });
    }

    /**
     * **The meter change in force at `beat` taken away**, the position
     * cursor's when none is named: the one before it goes on, and the changes
     * after it stay on the bars they start.
     */
    removeMeter(this: Counts, beat?: number): Promise<boolean> {
        return this.verbWith("remove_meter", { beat });
    }
}

/**
 * Composes {@link Counting} into `editor`, exactly as the Python package's
 * mixin is.
 *
 * @internal
 */
export function counting(editor: { prototype: object }): void {
    composed(Counting, editor);
}
