/**
 * Time: the beat<->second map, and the questions it answers.
 *
 * A **beat is not a unit of time**. It is a logical coordinate, and what turns
 * one into a second is the tempo -- which can change as it goes. So the two
 * things the word "tempo" covers are kept apart here:
 *
 * - the **tempo function**, what a user writes: the tempo at a beat, and how it
 *   moves from there (a step, a ramp);
 * - the **time map** ({@link TempoMap}), what everything queries: the second a
 *   beat falls on. It is the integral of `1 / tempo` over the beat axis, and it
 *   is computed once, in the native core, so every client and the editor answer
 *   from one implementation.
 *
 * The rule that follows, and the reason this module exists rather than a
 * `beats / tempo` in each caller: **a length in beats is not a duration**. The
 * same four beats last different seconds depending on where they sit, so
 * seconds come from two *positions* (`TempoMap.spanSecs`), never from a beat
 * count and a tempo.
 *
 * A {@link TempoClock} holds a map and reads it to pace and to stamp; this
 * module is the other half -- the same map read as a **question about the
 * music**, with no clock running and nothing playing:
 *
 * ```ts
 * const tempo = new TempoMap(1.0);        // one beat a second
 * tempo.ramp(8.0, 16.0, 1.0, 2.0);        // accelerate over bars 3-4
 * tempo.secsAt(16.0);                     // when does bar 5 arrive?   13.545...
 * tempo.spanSecs(8.0, 16.0);              // how long is the accelerando? 5.545...
 * tempo.spanBeats(0.0, 30.0);             // what fits in 30 seconds?  48.909...
 * ```
 *
 * **The shapes, and their closed forms.** Every shape is written over the
 * segment's *normalised position* `u = (b - b0) / db`, which is what makes the
 * rest of this work. Writing `T0` and `T1` for the tempos at the two ends:
 *
 * | shape | tempo `T(u)` |
 * | --- | --- |
 * | `"step"` | `T0` |
 * | `"linear"` | `T0 + (T1 - T0)*u` |
 * | `"exponential"` | `T0 * (T1/T0)**u` |
 * | a curvature `c` | `A + B*exp(c*u)`, with `B = -(T1-T0)/(1-exp(c))` and `A = T0 + (T1-T0)/(1-exp(c))` |
 *
 * A curvature of 0 **is** linear -- the knob is continuous through its middle
 * rather than a shape apart -- positive starts slow and negative starts fast.
 * That is `Env`'s own convention, and these are `Env`'s own shape numbers, so
 * one vocabulary spells a tempo curve and an amplitude curve. A shape is named
 * by the plain string a caller writes (`"lin"` and `"exp"` are accepted too),
 * and a unit the same way: `"beats"`, or `"seconds"` (`"secs"`). They are
 * options, not constants to import.
 *
 * **The seconds** are the integral of `1/T` over the beat axis. Per unit of
 * beat, `K` is that integral from `u = 0` to `u = 1`:
 *
 * | shape | `K` |
 * | --- | --- |
 * | `"step"` | `1/T0` |
 * | `"linear"` | `log(T1/T0) / (T1 - T0)` |
 * | `"exponential"` | `(1/T0 - 1/T1) / log(T1/T0)` |
 * | a curvature `c` | `(1 - log((A + B*exp(c))/(A + B))/c) / A` |
 *
 * so a stretch `db` beats wide lasts `db * K` seconds. **This is where an
 * average of the two tempos goes wrong**: over eight beats from 1 to 2 beats a
 * second the true length is `log(2)/0.125 = 5.545` s and the average says
 * `8/1.5 = 5.333` s -- a fifth of a second, audible and, drawn, visible.
 *
 * **The extent in seconds** follows from the same `K`, and it is why the shapes
 * are written over `u` rather than over beats: `K` does not depend on how wide
 * the segment is, so asking for a change that lasts `dt` seconds is one
 * division -- `db = dt / K` -- exact for every shape and never a search. For a
 * straight ramp that makes `db` the logarithmic mean of the two tempos times
 * the seconds.
 *
 * **The inverse** -- the beat falling on a second, which a running clock reads
 * on every `TempoClock.beats` -- is closed for `"linear"`
 * (`u = T0*(exp(k*s) - 1)/k`, `k = T1 - T0`) and for `"exponential"`
 * (`u = -log(1 - s*T0*log(T1/T0))/log(T1/T0)`). A curvature mixes `u` and
 * `exp(c*u)` and has **no** closed inverse, so the core solves it with a
 * safeguarded Newton iteration -- one implementation, so every client inverts to
 * the same place. It is also why `Env`'s `sin` and `wel` are **not** tempo
 * shapes: they integrate in closed form but invert transcendentally, and
 * inverting is the operation a clock cannot pay for on every read.
 *
 * The free conversions beside it are the rest of the time seam every client
 * shares -- the beat grid (`bar`, `beatInBar`, `quantDelay`) and the sample axis
 * (`secsToSamples`, `samplesToSecs`), and timecode, the hours, minutes, seconds
 * and frames of a frame rate (`timecode`, `timecodeSecs`) -- re-exported here so
 * the whole of "what
 * time is it, in which unit" reads from one import.
 */

import { requireCore } from "./core.ts";
import {
    bar as coreBar,
    beat_in_bar as coreBeatInBar,
    quant_delay as coreQuantDelay,
    samples_to_secs as coreSamplesToSecs,
    secs_to_samples as coreSecsToSamples,
    timecode as coreTimecode,
    timecode_secs as coreTimecodeSecs,
    TempoMap as CoreTempoMap,
} from "../core/clausters_core_web.js";

/**
 * The beat<->second map (see the module comment).
 *
 * The core's own class, behind a guard: constructing one before `loadCore` has
 * resolved says so, rather than failing as an unreadable read of an
 * uninitialised binding -- or, at a module's top level, taking the whole module
 * down with no message at all.
 */
/**
 * One entry of a document's authored tempo list, as {@link TempoMap.fromChanges}
 * reads it: the beat it takes effect on, the tempo in beats **per second** (a
 * document writing beats per minute divides once, where it reads its own
 * field), and whether it ramps to the next entry rather than stepping.
 */
export interface TempoChange {
    beats: number;
    tempo: number;
    ramp?: boolean;
}

/**
 * The multitrack's **beat -> second map** under a tempo that changes along it.
 *
 * A beat is a logical coordinate, not a unit of time; this is the function that
 * turns one into the other. It is the integral of `1 / tempo` over the beat
 * axis, computed once in the native core and bound by every client, so what an
 * editor draws and what a clock plays come from one implementation.
 *
 * It is **pure**: it knows nothing of *now*, answers the same for the same beat
 * forever, and is meaningful for a multitrack that has never been played. A
 * {@link TempoClock} holds one; so can a multitrack that no clock ever read.
 *
 * The rule it exists to enforce: a length in beats is **not** a duration. The
 * same four beats last different seconds depending on where they sit, so
 * seconds always come from `spanSecs` (two positions) and never from dividing a
 * beat count by a tempo.
 */
export class TempoMap extends CoreTempoMap {
    constructor(tempo = 1.0) {
        requireCore("a TempoMap");
        super(tempo);
    }

    /**
     * One constant-tempo segment with `baseBeats` falling on `baseSeconds`: a
     * constant tempo whose grid is placed anywhere on the time axis, not only
     * at beat 0 on second 0.
     */
    static anchored(
        tempo: number, baseBeats: number, baseSeconds: number,
    ): TempoMap | undefined {
        requireCore("TempoMap.anchored");
        return CoreTempoMap.anchored(tempo, baseBeats, baseSeconds) as TempoMap | undefined;
    }

    /**
     * **A map from a document's authored tempo entries**, plus the tempo one
     * that never said one leaves to its reader.
     *
     * The bridge a reader of a document would otherwise take three decisions to
     * write: a ramp reaches the *next* entry, the default is prepended when the
     * first entry is past beat 0, and no entries at all is the default alone.
     * `undefined` for entries the crate will not take -- out of order, or a
     * tempo that is not finite and positive.
     *
     * The entries go in as a list, the way the Python client takes them; the
     * JSON the wasm boundary reads is accepted too, since a document's `tempo`
     * field often arrives as text and re-parsing it to re-serialize it is work
     * for nothing.
     */
    static fromChanges(
        changes: readonly TempoChange[] | string, defaultTempo = 1.0,
    ): TempoMap | undefined {
        requireCore("TempoMap.fromChanges");
        const text = typeof changes === "string"
            ? changes
            : JSON.stringify([...changes]);
        return CoreTempoMap.fromChanges(text, defaultTempo) as TempoMap | undefined;
    }

    /**
     * A map read back from what {@link TempoMap.dump} wrote.
     *
     * The breakpoints are replayed through the ordinary writers, so a stored
     * map that loads is one this client could have written and every rule a
     * live gesture obeys is checked here. `undefined` otherwise.
     */
    static load(json: string): TempoMap | undefined {
        requireCore("TempoMap.load");
        return CoreTempoMap.load(json) as TempoMap | undefined;
    }

    /**
     * An independent copy -- a **fork**, for when two tempi should stop being
     * one. Handing a map to a clock does not copy: a clock adopts what it is
     * given, which is what lets two clocks read one map.
     */
    copy(): TempoMap {
        return super.copy() as TempoMap;
    }
}


/** The canonical value for a length measured on the **beat** axis. */
export const BEATS = "beats";
/** The canonical value for a length measured in wall clock. */
export const SECONDS = "seconds";

/**
 * What a length is measured in, as an **option**: a plain string, the way a
 * shape or a ruler is, rather than a constant to import from somewhere.
 * `"secs"` is `"seconds"` said shorter. A stretch of beats and a stretch of
 * seconds are different stretches under any tempo but a constant one, so which
 * one a number is has to be said -- and an unknown spelling is refused rather
 * than quietly taken for beats.
 */
export type TimeUnit = "beats" | "seconds" | "secs";

const UNITS: Record<string, string> = {
    beats: BEATS, seconds: SECONDS, secs: SECONDS,
};

/** A unit option as its canonical value. Throws on anything else. */
export function timeUnit(spec: TimeUnit): string {
    const unit = UNITS[spec];
    if (unit === undefined) {
        throw new Error(
            `unknown time unit ${JSON.stringify(spec)}; use one of `
            + `${Object.keys(UNITS).sort().join(", ")}`,
        );
    }
    return unit;
}

/** A segment's tempo is constant. */
export const STEP = "step";
/** A segment's tempo ramps linearly (in beats) to the next breakpoint. */
export const LINEAR = "linear";
/** A segment's tempo ramps geometrically -- equal *ratios* over equal stretches
 * of beat, so 60->120 and 120->240 are the same move. */
export const EXPONENTIAL = "exponential";

/**
 * The shape of a tempo curve: a name, or a numeric curvature where 0 is
 * linear, positive starts slow and negative starts fast.
 */
export type CurveSpec = string | number;

/** An envelope of tempos, of finite duration -- `Env`'s shape, without a gate. */
export interface TempoEnvelope {
    /** The tempos, one more than `times`. */
    levels: number[];
    /** The extents, one per segment. */
    times: number[];
    /** The shape of each segment, or one for all of them. */
    curves?: CurveSpec[] | CurveSpec;
    /** Refused for a tempo: a document's tempo has no gate to sustain on. */
    releaseNode?: number | null;
    /** Refused for a tempo, for the same reason. */
    loopNode?: number | null;
}

// The shapes a tempo curve can take, as the envelope shape numbers the core
// reads. They are `Env`'s own numbers, so one vocabulary spells a tempo curve
// and an amplitude curve -- but only these, plus a numeric curvature, are tempo
// shapes: `sin` and `wel` integrate in closed form and invert transcendentally,
// and inverting is what a running clock does on every read.
const SHAPES: Record<string, number> = {
    step: 0, lin: 1, linear: 1, exp: 2, exponential: 2,
};

/**
 * A shape name or a numeric curvature as the `[number, curvature]` pair the
 * core reads.
 */
export function tempoShape(spec: CurveSpec): [number, number] {
    if (typeof spec === "number") return [5, spec];
    const number = SHAPES[spec];
    if (number === undefined) {
        throw new Error(
            `unknown tempo shape ${JSON.stringify(spec)}; use one of `
            + `${Object.keys(SHAPES).sort().join(", ")} or a numeric curvature`,
        );
    }
    return [number, 0];
}

/**
 * **Writes a whole tempo envelope on `map` from beat `at`** -- one more tempo
 * than extents, one shape per segment (one shape for all of them, or a list).
 *
 * The Python client spells this `TempoMap.env(...)`; the map is a generated
 * wasm class here, which cannot grow a method, so the wrapper is a function
 * taking the map. Same arguments, same order, same result.
 *
 * The envelope is of **finite duration**: after its last segment the tempo it
 * reached holds. `unit` says what the extents measure -- in `"seconds"` each
 * segment's width in beats is solved exactly rather than searched for.
 */
export function tempoEnv(
    map: TempoMap,
    at: number,
    tempos: number[],
    extents: number[],
    curves: CurveSpec[] | CurveSpec = "linear",
    unit: TimeUnit = "beats",
): void {
    const list = Array.isArray(curves) ? curves : extents.map(() => curves);
    if (list.length !== extents.length) {
        throw new Error(
            `curves (${list.length}) must be one per extent (${extents.length})`,
        );
    }
    const pairs = list.map(tempoShape);
    const ok = map.env(
        at,
        new Float64Array(tempos),
        new Float64Array(extents),
        new Uint32Array(pairs.map((p) => p[0])),
        new Float64Array(pairs.map((p) => p[1])),
        timeUnit(unit) === SECONDS,
    );
    if (!ok) {
        throw new Error(
            "an envelope needs one more tempo than extents, every tempo finite "
            + "and > 0, every extent > 0, and shapes a tempo curve has",
        );
    }
}

/**
 * **Every segment of `map`**, in order -- the whole tempo function as the
 * `[beat, second, tempo, shape, curve]` rows the map holds.
 *
 * The Python client spells this `TempoMap.segments()`; the map is a generated
 * wasm class here, which cannot grow a method, so the wrapper is a function
 * taking the map -- the same shape {@link tempoEnv} takes, for the same reason.
 */
export function tempoSegments(map: TempoMap): number[][] {
    const out: number[][] = [];
    for (let i = 0; i < map.len; i += 1) {
        const row = map.segment(i);
        if (row) out.push(Array.from(row));
    }
    return out;
}

/**
 * The bar a beat position falls in, on a grid of `quant` beats per bar
 * (0-based; `quant <= 0` -> bar 0).
 *
 * A bar count is a reading of the *beat* axis, so it needs no map: bars are
 * beats grouped, not seconds grouped.
 */
export function bar(beats: number, quant: number): number {
    requireCore("bar");
    return coreBar(beats, quant);
}

/**
 * The beat within its bar, on a grid of `quant` beats per bar (0-based). The
 * other half of {@link bar}.
 */
export function beatInBar(beats: number, quant: number): number {
    requireCore("beatInBar");
    return coreBeatInBar(beats, quant);
}

/**
 * Beats to wait from `pos` for the next `quant` boundary (a position already on
 * one waits 0; `quant <= 0` -> now).
 *
 * The shared quantization rule every client applies, and what `play`'s `quant`
 * argument is computed with.
 */
export function quantDelay(pos: number, quant: number): number {
    requireCore("quantDelay");
    return coreQuantDelay(pos, quant);
}

/**
 * Seconds -> a sample count at `sampleRate`, rounded the way the server rounds.
 * A length of audio crosses on this and never on a tempo: its seconds were
 * fixed before any tempo was.
 */
export function secsToSamples(secs: number, sampleRate: number): number {
    requireCore("secsToSamples");
    return coreSecsToSamples(secs, sampleRate);
}

/**
 * A sample count -> seconds at `sampleRate` -- the inverse of
 * {@link secsToSamples}.
 */
export function samplesToSecs(samples: number, sampleRate: number): number {
    requireCore("samplesToSecs");
    return coreSamplesToSecs(samples, sampleRate);
}

/**
 * **The timecode of the instant `secs`** at `fps` frames a second:
 * `HH:MM:SS:FF`, the label of the frame the clock is in.
 *
 * `fps` is a whole number (24, 25, 30, 50, 60) or one slowed by 1000/1001
 * (23.976, 29.97, 59.94), which still counts its frames by the whole number.
 * `drop` counts a slowed multiple of 30 **drop frame**, skipping two labels a
 * minute (four at 59.94) but each tenth so the count keeps with the clock,
 * written `HH:MM:SS;FF`. The hours count on past 24, and a time before zero has
 * a minus sign.
 *
 * ```ts
 * timecode(3723.2, 25);          // "01:02:03:05"
 * timecode(3600.0, 29.97, true); // "01:00:00;00"
 * ```
 *
 * Throws a `RangeError` for a rate that is none.
 */
export function timecode(secs: number, fps: number, drop = false): string {
    requireCore("timecode");
    try {
        return coreTimecode(secs, fps, drop);
    } catch {
        throw new RangeError(noRate(fps, drop));
    }
}

/**
 * **The second a written timecode starts at** at `fps` frames a second: the
 * inverse of {@link timecode}. `HH:MM:SS:FF`, or fewer fields counted from the
 * frames (`SS:FF`, `MM:SS:FF`), separated by `:`, `;` or `.`; a label a
 * drop-frame count skips reads as the first one it keeps.
 *
 * Throws a `RangeError` for text that is not a timecode at that rate (a frame
 * past the rate, a minute or a second past 59) and for a rate that is none.
 */
export function timecodeSecs(text: string, fps: number, drop = false): number {
    timecode(0, fps, drop);
    const secs = coreTimecodeSecs(String(text), fps, drop);
    if (Number.isNaN(secs)) {
        throw new RangeError(`${JSON.stringify(text)} is not a timecode at ${fps} frames a second`);
    }
    return secs;
}

function noRate(fps: number, drop: boolean): string {
    return drop
        ? `drop frame counts 29.97 or 59.94 frames a second, not ${fps}`
        : `a frame rate is a whole number or 1000/1001 of one, not ${fps}`;
}
