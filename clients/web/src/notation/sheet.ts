// The score model: notation as data, and operations as data over it (mirrors
// `clausters/notation/sheet.py`).
//
// A **sheet** is a plain object -- two durational structures that do not contain
// each other, the metric layout (`grid`) and the content (`staves` of voices of
// items), with every duration an exact rational written `[numerator,
// denominator]`. It is data all the way: this module holds no handle, nothing
// has to be freed, and composing operations creates no intermediate anybody
// owns.
//
// **The logic is not here.** Every operation -- its arithmetic, its validation
// and its refusals -- is `clausters_notation`, reached through the core's
// wasm door, and this module is a shell of names that assembles the operation
// and hands it over. That is not only the non-divergence rule: a **standalone
// host has no client language in the process at all**, and a score it opens has
// to be editable there, which is only true while the whole vocabulary lives on
// the Rust side. An operation that worked because a client computed something
// first would be one a standalone could not perform.
//
// The same rule draws the line inside this file. Naming an operation is this
// shell's; *resolving* one is not. `transpose(sheet, 2, { span: measures(3,
// 10) })` builds a payload and sends it; turning "measures 3 to 10" into a
// stretch of time is arithmetic against the grid, it changes the moment a meter
// changes or a bar is irregular, and it is done once, in Rust, for every
// client.

import {
    interpretation as coreInterpretation,
    itemId as coreItemId,
    meiToSheet,
    sheetApply,
    sheetOps,
    sheetPerform,
    sheetReadEvents,
    sheetRenderEvents,
    sheetToMei,
    voiceToSheet as coreVoiceToSheet,
} from "../core/clausters_core_web.js";
import type { Slot } from "./mei.ts";

/**
 * An exact rational, as `[numerator, denominator]` -- a duration or a position
 * in whole notes, so a quarter is `[1, 4]` and a triplet eighth `[1, 12]`.
 */
export type Ratio = [number, number];

/** One staff of a {@link Sheet}: its clef and its voices' items, in order. */
export interface SheetStaff {
    clef: string;
    // An item has more fields than its id, which are its kind's.
    voices: { items: any[]; [key: string]: unknown }[];
    [key: string]: unknown;
}

/**
 * A score as data. Deliberately loose here: the shape is the core's, it grows
 * with each milestone, and a client that pinned every field would have to be
 * edited every time the model does -- which is how two clients come to disagree
 * about what a sheet is.
 */
export interface Sheet {
    grid: unknown;
    key: string;
    staves: SheetStaff[];
    [key: string]: unknown;
}

/** One operation: the verb under `op`, its parameters beside it. */
export interface Op {
    op: string;
    [key: string]: unknown;
}

/**
 * How the symbols are read: the whole of what the interpreter believes. Loose
 * for the same reason a {@link Sheet} is -- the fields are the core's, they grow
 * with the reading, and a client that pinned them would drift from it.
 */
export interface Interpretation {
    beat_unit: number;
    amp: number;
    dynamics: Record<string, number>;
    accents: unknown[];
    [key: string]: unknown;
}

/** One sounding note, as the interpreter heard it. */
export interface PerformedNote {
    /** Onset, in beats. */
    t: number;
    /** The **written** value, in beats. */
    dur: number;
    /** How long it is **held**, in beats. */
    sustain: number;
    /** MIDI note number. */
    pitch: number;
    /** Linear amplitude. */
    amp: number;
    /** The staff it is written on, 0-based from the top. */
    staff: number;
    /** The voice of that staff, 0-based. */
    voice: number;
    /** The model id of the item it came from. */
    id: number;
    /**
     * Which enharmonic spelling the writer chose -- `"sharp"` or `"flat"` --
     * where the note is altered at all; absent on a natural, where nothing was
     * chosen. A written fact on a sounding note, and here for one reason: a
     * client that plays a score and writes it back has only `pitch`, and a
     * number cannot tell A flat from G sharp.
     */
    spelling?: string;
    /**
     * `"written"` where the accidental is one the writer wants printed even
     * though the key already implies it -- a courtesy sign.
     */
    accidental?: string;
    /** A glissando (MEI's `gliss`): the semitones the pitch moves by while it is held. */
    gliss?: number;
    /**
     * Where the glissando starts, in beats from the onset: absent (0) but on a
     * note tied into others, whose glissando starts at the last of them.
     */
    gliss_from?: number;
    /**
     * The hairpin over the note while it is held: how its level moves under a
     * crescendo or a diminuendo, as `[beats from its onset, factor of its
     * amp]` pairs, straight between them; absent where the level holds.
     */
    hairpin?: [number, number][];
    /**
     * What is written on the note beyond its pitch and value, **verbatim** --
     * not what the interpreter made of it. A staccato is already honoured in
     * `sustain` and is still here, because a client writing the note back
     * writes the staccato rather than a shortened length. Absent where the
     * note carries nothing.
     */
    marks?: MarkOptions;
}

/** One entry of the operation catalog. */
export interface OpSpec {
    op: string;
    required: string[];
    optional: string[];
}

/** What is written above the music: the title, and who wrote it. */
export interface HeaderFields {
    title?: string;
    subtitle?: string;
    composer?: string;
    lyricist?: string;
    arranger?: string;
    translator?: string;
    copyright?: string;
    /** The footnotes, one line each. */
    notes?: string[];
    /** Where the fields somebody moved are written, by field (`note` for every footnote). */
    places?: Record<string, TextPlace>;
}

/** A cell of the page's head or foot, and the pages a text is written on. */
export interface TextPlace {
    region: "head" | "foot";
    halign: "left" | "center" | "right";
    valign: "top" | "middle" | "bottom";
    pages: "first" | "all";
}

/** What {@link transpose} takes past the interval itself. */
export interface TransposeOptions {
    /** The diatonic size of the interval, in places on the staff. */
    steps?: number;
    /** What to move; everything, by default. */
    span?: unknown;
}

/**
 * Lift a **voice** -- the flat slot stream, `{ midis: [60], ticks: 8 }` per note
 * or chord and `{ ticks: 8 }` per rest -- into a sheet.
 *
 * The bridge a client crosses once. Reducing `seq` data to slots reads this
 * language's types and stays in this client; everything above the slot is the
 * shared model. Ticks become exact durations and MIDI numbers become
 * **spelled** pitches in the accidental world `key` implies -- the only choice a
 * bare number leaves, and the reason the key is asked for here rather than at
 * the end.
 *
 * A slot may also carry **what is written on the note**, each field optional
 * and each a musical fact rather than an instruction to the engraver:
 * `articulations`, `dynamic`, `ornament`, `grace`, `stem`, `sounding` (how long
 * it is held, in ticks, when no symbol says it), `spelling`
 * (`"sharp"`/`"flat"`, against the key's own world), `accidental` (`"written"`
 * for a sign to be printed) and `tie`. A slot carrying none of them produces
 * exactly the item it always did, and an unknown key is refused rather than
 * dropped.
 *
 * What a slot cannot say is anything that is not one note's -- a slur, a meter
 * change, a title. Those are written *beside* the voice, with the verbs below,
 * and the **nth slot becomes the item with id n + 1**, which is how a caller
 * names its own notes to them.
 */
export function fromVoice(
    voice: Slot[],
    { meter = "4/4", clef = "G2", key = "C" }: { meter?: string; clef?: string; key?: string } = {},
): Sheet {
    return JSON.parse(coreVoiceToSheet(JSON.stringify(voice), meter, clef, key)) as Sheet;
}

/**
 * Apply one operation to `sheet`, returning the new sheet.
 *
 * `op` names the verb under `op` and carries its parameters beside it
 * (`{ op: "transpose", semitones: 2 }`). The verb-shaped helpers below build
 * these, and this is what they all call; reach for it directly to send an
 * operation this shell has no helper for yet.
 *
 * Throws with the core's own sentence when the operation is refused -- a measure
 * range that runs backwards, a parameter that is not readable. Nothing changes
 * on a refusal: the sheet crossed by value, so the caller still holds what it
 * sent.
 */
export function apply(sheet: Sheet, op: Op): Sheet {
    return JSON.parse(sheetApply(JSON.stringify(sheet), JSON.stringify(op))) as Sheet;
}

/**
 * Write `sheet` out as MEI -- what {@link engrave} and {@link Score} read.
 *
 * Throws with the emitter's reason when the model holds something MEI cannot be
 * written for yet: a duration that is not an exact note value (a tuplet), an
 * accidental past a double, or more than one voice. Each says which it is, so a
 * caller knows whether it is wrong or early.
 */
export function toMei(sheet: Sheet): string {
    return sheetToMei(JSON.stringify(sheet));
}

/**
 * Read an MEI **document** into a sheet.
 *
 * The other return path, and not the one {@link toNotes} is: that turns a score
 * into sound, this turns a *document* into a score. A page opened from typed
 * text -- ABC, MusicXML, a hand-written MEI -- is a document and nothing else
 * until this reads one, which is why none of the verbs above can touch it
 * before that.
 *
 * There is one input format rather than four: the engraver normalizes whatever
 * it loaded to MEI, so hand it `Score.mei()` and every importer verovio has is
 * covered.
 *
 * What the model does not hold is **what the engraver recomputes when nobody
 * chose it** -- the line breaks that merely fit, the staff
 * geometry -- so it is not read and is not loss. What a writer chose is held:
 * the header, the barlines, the breaks, the beams. Ids written by this layer
 * come back; a document from anywhere else gets fresh ones.
 *
 * Throws when the text is not readable XML or carries no score.
 */
export function fromMei(mei: string): Sheet {
    return JSON.parse(meiToSheet(mei)) as Sheet;
}

/**
 * The default **reading** of a score: every number {@link toNotes} depends on.
 *
 * What a staccato does to a length, what `mf` is in amplitude, how far a
 * crescendo travels, which positions in the bar are stressed. Read it, change
 * what you disagree with, and pass it back to {@link toNotes} -- that is the
 * whole of overriding an interpretation, and nothing in the core is edited to
 * play a score in another style.
 *
 * It comes from Rust rather than being written here for the same reason the
 * operations do: two clients each holding their own copy of the dynamics table
 * play the same score at two amplitudes, and nothing compares them. It is also
 * the **parity surface** for the reading, since the interpretation rides inside
 * a payload and the binding table cannot see its fields.
 */
export function interpretation(): Interpretation {
    return JSON.parse(coreInterpretation()) as Interpretation;
}

/**
 * Read `sheet` into the notes it **sounds**, in time order.
 *
 * The path back out of the score, and the reason it is not a conversion: the
 * symbols mean something. A staccato shortens the sound and moves no attack, a
 * dynamic governs every note after it until the next one, a hairpin is a shape
 * over a stretch of notes rather than a mark on any of them, and a tie is one
 * sound of the summed length.
 *
 * Each note carries **two lengths** -- `dur`, what is written, and `sustain`,
 * what is heard -- in beats (a quarter is one beat by default,
 * `interp.beat_unit`); plus `t`, `pitch`, `amp`, the `staff` and `voice` it was
 * written on, and the model `id` it came from. The pair of lengths maps
 * straight onto an `Event`'s `dur` and `sustain`, which is what
 * {@link toTimeline} does.
 *
 * `interp` is the reading ({@link interpretation}); left out, the default. Any
 * field left out of it keeps its default, so overriding one is a one-key
 * object.
 *
 * **The instrument is not in the notation** -- a staff does not say what plays
 * it -- so the notes name their staff and the binding is made where the score is
 * rendered.
 */
/**
 * Render `sheet` into **the data of a sequence**, one way: what
 * `seq.EventSequence.fromData` reads.
 *
 * Every sounding note is an event -- a chord one event per note -- with what
 * it sounds (`midinote`, `dur`, `sustain`, `amp`) and what it is on the page,
 * in the notation keys (`pitches`, `value`, `staff`, `voice` and its marks).
 * Each voice renders on a `channel` of its own. A staff's dynamics and
 * hairpins are a curve of its channels (`interp.dynamics_as`: `"attack"`,
 * `"curve"` or `"both"`, the default; `interp.dynamics_cc` names the
 * controller, 11), the lanes of a staff with several voices sharing a `group`
 * in their target. What is no note's -- the grid, the key, the clefs, the
 * header, the page, the rests, the spanners over event ids -- is the sequence's
 * `notation` section.
 *
 * Nothing travels back: what a roll does to the sequence stays in it.
 * `Score.renderEvents` is this, for an open score.
 */
export function renderEvents(sheet: Sheet, interp?: Interpretation): RenderedSequence {
    return JSON.parse(
        sheetRenderEvents(JSON.stringify(sheet), interp ? JSON.stringify(interp) : ""),
    ) as RenderedSequence;
}

/**
 * **How a sequence is read into a score** where its events do not say: the
 * transcription. Every key is optional.
 */
export interface Transcription {
    /** The meter, as `"3/4"`. Left out, the sequence's own, else 4/4. */
    meter?: string;
    /**
     * The key, as a tonic name (`"Bb"`). Left out, the sequence's own, else
     * the signature most of its notes are in.
     */
    key?: string;
    /**
     * The clef of every staff the sequence does not say one for. Left out,
     * each staff's is chosen by its register.
     */
    clef?: string;
    /** Which written value a beat is, as its denominator: `4`, a quarter. */
    beatUnit?: number;
    /**
     * The smallest written value an onset is snapped to, as its denominator:
     * `16`, a sixteenth.
     */
    division?: number;
    /**
     * The tuplets a beat may be read as, each the parts it is divided in:
     * `[3]` admits triplets and `[]` none; left out, the ones the notes were
     * written on.
     */
    tuplets?: number[];
    /** The most voices found on one staff: `2`. */
    voices?: number;
    /** Whether levels are read back as dynamics and hairpins: `true`. */
    dynamics?: boolean;
}

/** The keys of a {@link Transcription}. */
export const TRANSCRIPTION_KEYS = [
    "meter",
    "key",
    "clef",
    "beatUnit",
    "division",
    "tuplets",
    "voices",
    "dynamics",
] as const;

/** A sequence read into a score: the sheet, and which item each event became. */
export interface ReadSequence {
    /** The score. */
    sheet: Sheet;
    /** `[event id, item id]` for every note read; a chord's events name one item. */
    items: [number, number][];
}

/**
 * Read **the data of a sequence** into a score -- the way back from
 * {@link renderEvents} -- and answer the sheet with which item each event
 * became.
 *
 * What the events say of their page is written as they say it -- the notation
 * keys (`seq.NOTATION_KEYS`) and, in a sequence a score was rendered into, its
 * `notation` section, so that one reads back as it was written. What they do
 * not say is decided by `how`, the {@link Transcription}:
 *
 * - `meter`: left out, the sequence's own, else 4/4. No meter is found in a
 *   performance.
 * - `key`: left out, the sequence's own, else the signature most of its notes
 *   are in. A number is spelled by it, the spelling nearest the tonic on the
 *   line of fifths, or by the event's `spelling`.
 * - `clef`: left out, the sequence's own, else chosen by each staff's register.
 * - `beatUnit` (4): which written value a beat is.
 * - `division` (16): the smallest written value an onset is snapped to.
 * - `tuplets`: `[3]` admits triplets, read in a beat whose onsets they fit
 *   clearly better, and `[]` none. Left out, the ones the notes start on
 *   exactly, as they do when they were written on a triplet grid; what a hand
 *   played has none.
 * - `voices` (2): the most voices found on one staff. A staff is what the
 *   events say, else a channel -- in an MPE zone, where a channel is one
 *   note's, one staff for the zone -- and a note that starts under another
 *   goes to the next voice.
 * - `dynamics` (`true`): whether levels are read back -- a curve of the
 *   staff's channel made of steps and straight ramps as dynamics and hairpins,
 *   else a dynamic where the level of the notes changes. A curve of any other
 *   shape was drawn by hand and is no hairpin.
 *
 * `interp` is the reading whose dynamics name a level. **The sequence is not
 * changed**: what was played keeps the times that arrived, and reading it
 * again with another `how` is all changing it takes.
 */
export function readEvents(
    sequence: unknown,
    how: Transcription = {},
    interp?: Interpretation,
): ReadSequence {
    const unknown = Object.keys(how).find(
        (key) => !(TRANSCRIPTION_KEYS as readonly string[]).includes(key),
    );
    if (unknown !== undefined) {
        throw new TypeError(
            `a sequence is not read by "${unknown}": a transcription has ` +
                TRANSCRIPTION_KEYS.join(", "),
        );
    }
    const { beatUnit, ...written } = how;
    const said: Record<string, unknown> = { ...written };
    if (beatUnit !== undefined) said.beat_unit = beatUnit;
    for (const key of Object.keys(said)) {
        if (said[key] === undefined || said[key] === null) delete said[key];
    }
    return JSON.parse(
        sheetReadEvents(
            JSON.stringify(sequence),
            JSON.stringify(said),
            interp ? JSON.stringify(interp) : "",
        ),
    ) as ReadSequence;
}

/** A sequence as {@link renderEvents} writes it: plain data. */
export interface RenderedSequence {
    /** The events, each with its id, its beat and its keys. */
    events: { id: number; at: number; data: Record<string, unknown> }[];
    /** The curves over the whole sequence: a staff's dynamics, per channel. */
    automation?: Record<string, unknown>[];
    /** What is no note's: the grid, the key, the page, the spanners. */
    notation?: Record<string, unknown>;
    [key: string]: unknown;
}

export function toNotes(sheet: Sheet, interp?: Interpretation): PerformedNote[] {
    return JSON.parse(
        sheetPerform(JSON.stringify(sheet), interp ? JSON.stringify(interp) : ""),
    ) as PerformedNote[];
}

/**
 * Which **model item** the engraved element `elementId` belongs to, or
 * `undefined` where it was not written from one.
 *
 * The step between a selection on the page and a verb on the model. The page
 * names elements the way the emitter wrote them -- `n7` is the item, `n7-2` a
 * part of it split across a barline, `n7-p1` one pitch of a chord -- and all
 * three are item 7, which is what lets a gesture anywhere on a note reach the
 * note.
 *
 * It comes from the core rather than being spelled out here, because the answer
 * is the *emitter's*: a client reading the ids itself would disagree the first
 * time a split or a chord was spelled differently.
 */
export function itemId(elementId: string): number | undefined {
    const id = coreItemId(elementId);
    return id < 0 ? undefined : id;
}

/**
 * Every operation the core knows, each naming its required and optional
 * parameters.
 *
 * **The parity surface the binding table cannot provide.** Operations ride
 * inside a payload through one symbol, so nothing fails when one client grows a
 * verb the other lacks -- the same structural blindness that let five builder
 * divergences stand. Both clients are read against this list instead.
 */
export function ops(): OpSpec[] {
    return JSON.parse(sheetOps()) as OpSpec[];
}

/**
 * The span of measures `first` to `last`, **1-based and inclusive** -- the
 * numbers a reader says out loud.
 *
 * This only *names* the span. What stretch of time it covers is resolved by the
 * core against the grid, because that answer changes with a meter change or an
 * irregular bar and two clients computing it separately would disagree about
 * which notes an edit touches.
 */
export function measures(first: number, last: number): unknown {
    return { measures: [first, last] };
}

/**
 * Move every note by an interval, keeping the spelling the interval implies: a
 * major third up from C is E, not F-flat.
 *
 * `semitones` is the chromatic size, positive upward. `steps` is the diatonic
 * size -- how many places the notehead moves on the staff -- and left out it is
 * the ordinary reading of that many semitones (4 semitones is a major third, so
 * 2 steps). Pass it to ask for the interval nobody's shorthand means, a
 * diminished third over a major second.
 *
 * `span` limits what moves ({@link measures}); left out, everything moves.
 */
export function transpose(
    sheet: Sheet,
    semitones: number,
    { steps, span }: TransposeOptions = {},
): Sheet {
    const op: Op = { op: "transpose", semitones };
    if (steps !== undefined) op.steps = steps;
    if (span !== undefined) op.span = span;
    return apply(sheet, op);
}

/**
 * A written pitch: the letter its notehead sits on, its scientific octave (`4`
 * is the octave of middle C) and how many semitones it is altered by.
 *
 * Naming a pitch, not deriving one. Spelling a MIDI number is a *rule* -- `F#`
 * and `Gb` are one number and two notes -- so it happens in the core, on the way
 * in through {@link fromVoice}; a caller writing a note into a score names the
 * note it means.
 */
export function pitch(step: string, octave: number, alter = 0): unknown {
    return { step, octave, alter };
}

/** An exact ratio, as a pair or a whole number. */
function ratio(value: Ratio | number): Ratio {
    return Array.isArray(value) ? value : [value, 1];
}

function withSpan(op: Op, span?: unknown): Op {
    if (span !== undefined) op.span = span;
    return op;
}

// -- the operators: what rearranges a whole score -----------------------------

/**
 * `other` after `sheet`.
 *
 * Each voice continues the voice in the same position, with a rest filling any
 * that ran short. The **grid is the first score's, continued**: when it ends on
 * a barline, the second score's meters follow it, so a 4/4 section before a 3/4
 * one is exactly that. When it ends mid-measure there is no barline for the
 * second grid to start at, and a second score with a metric layout of its own is
 * refused rather than silently re-barred.
 */
export function concat(sheet: Sheet, other: Sheet): Sheet {
    return apply(sheet, { op: "concat", sheet: other });
}

/**
 * `other` at the same time as `sheet`.
 *
 * `asStaff: false` writes its voices on the same staves -- counterpoint on one
 * staff; `true` appends staves below -- a second hand or instrument. Both are
 * superposition; the difference is where the notes are written.
 *
 * Throws when the two grids differ: two scores cannot share a moment while
 * disagreeing about where the barlines are.
 */
export function stack(sheet: Sheet, other: Sheet, { asStaff = false } = {}): Sheet {
    return apply(sheet, { op: "stack", sheet: other, as_staff: asStaff });
}

/**
 * A stretch played `count` times in a row -- `2` is one repeat, `1` changes
 * nothing.
 *
 * The copies go where the original is, pushing what follows later, and the grid
 * grows by as many measures as the stretch spans. `count: 0` is refused: that is
 * a deletion, and it has its own verb.
 */
export function repeat(sheet: Sheet, count: number, { span }: { span?: unknown } = {}): Sheet {
    return apply(sheet, withSpan({ op: "repeat", count }, span));
}

/**
 * The span's items in reverse order, voice by voice.
 *
 * The durations come back mirrored, so the stretch lasts exactly as long as it
 * did and the grid is untouched. A tie travels with the pair it joined.
 */
export function retrograde(sheet: Sheet, { span }: { span?: unknown } = {}): Sheet {
    return apply(sheet, withSpan({ op: "retrograde" }, span));
}

/**
 * Mirror the span's pitches about `axis` ({@link pitch}).
 *
 * Exact in both dimensions the model keeps apart: the notehead reflects across
 * the axis on the staff and the sound reflects across it in semitones, with the
 * accidental taking up what is left -- which is what an inversion written by hand
 * looks like. Without an axis, the line turns about its own first note.
 */
export function invert(
    sheet: Sheet,
    { axis, span }: { axis?: unknown; span?: unknown } = {},
): Sheet {
    const op: Op = { op: "invert" };
    if (axis !== undefined) op.axis = axis;
    return apply(sheet, withSpan(op, span));
}

/**
 * Multiply the span's written values. Augmentation is `[2, 1]`, diminution
 * `[1, 2]`, and anything else is the same operation at another ratio.
 *
 * **The grid does not move**, which is the point: the phrase is re-barred
 * against the barlines it already had, tying across them where a value now
 * overruns one.
 */
export function stretch(
    sheet: Sheet,
    factor: Ratio | number,
    { span }: { span?: unknown } = {},
): Sheet {
    return apply(sheet, withSpan({ op: "stretch", factor: ratio(factor) }, span));
}

// -- the operators: what rearranges the metric layout --------------------------

/**
 * Put `count`/`unit` in force from `measure` (counting from 1).
 *
 * The grid alone changes: the same notes fall in different measures afterwards,
 * which is what changing the meter of a score means.
 */
export function setMeter(sheet: Sheet, measure: number, count: number, unit: number): Sheet {
    return apply(sheet, { op: "set_meter", measure, count, unit });
}

/**
 * Open `count` empty measures before measure `at`.
 *
 * Time is added, so both structures move: a rest of the new measures' length is
 * written in, and every meter after the cut slides along with the music.
 */
export function insertMeasures(sheet: Sheet, at: number, count: number): Sheet {
    return apply(sheet, { op: "insert_measures", at, count });
}

/**
 * Take measures `first` to `last` out, with whatever was written in them. The
 * other half of {@link insertMeasures}, and the same rule.
 */
export function removeMeasures(sheet: Sheet, first: number, last: number): Sheet {
    return apply(sheet, { op: "remove_measures", first, last });
}

// -- the edit verbs: what a hand does to one item ------------------------------

/**
 * Write a new note, chord or rest into a voice.
 *
 * `after` names the item it follows (by id) and puts it in that item's own
 * voice; without one it goes first, on `staff`/`voice`. No `pitches` and no
 * `position` is a rest.
 * Everything after it moves later by `dur`: writing a note into finished music
 * adds time.
 */
export function insert(
    sheet: Sheet,
    dur: Ratio | number,
    { after, pitches = [], position, staff = 0, voice = 0 }: {
        after?: number;
        pitches?: unknown[];
        /**
         * A place on the staff -- whole diatonic steps from its **top line**,
         * positive upward -- which is what a press on the page reports during
         * note entry, since a renderer can measure a place and not a pitch. Given,
         * the pitch is worked out from that staff's clef and the key, so
         * clicking the middle line in E flat writes a B flat and no client has
         * to know how to read a C clef. `pitches` wins where both are given.
         */
        position?: number;
        staff?: number;
        voice?: number;
    } = {},
): Sheet {
    const op: Op = { op: "insert", dur: ratio(dur), pitches, staff, voice };
    if (after !== undefined) op.after = after;
    if (position !== undefined) op.position = position;
    return apply(sheet, op);
}

/**
 * Write a note, chord or rest over a stretch of one voice, as note entry does:
 * `dur` from `at` in `voice` on `staff` becomes the new item, and **nothing
 * else moves** -- not {@link insert}, which adds time.
 *
 * `at` is whole notes from the start; without it, `item` names the item whose
 * time it starts at -- what a press on the page reports during note entry, the
 * element whose column it fell in -- and with neither it is the start. What the
 * stretch covered goes: a note it starts inside keeps the part before it, one
 * it ends inside leaves a rest for the part after, a voice that ends before
 * `at` is padded with a rest, and a voice the staff does not have yet is made
 * -- which is how a second voice is written. No `pitches` and no `position` is
 * a rest; `position` is a place on the staff, as for {@link insert}.
 *
 * With `chord`, the one pitch joins the note that starts there instead, and
 * nothing else changes; refused where no note starts there.
 *
 * `dur` is what the value lasts where it starts -- `[1, 12]` for an eighth of a
 * triplet -- and it is distributed over what follows: past the end of a
 * {@link tuplet} it goes on as a tied item, in the proportion there. What
 * passes the end of the last measure is not written, and no measure is added:
 * {@link insertMeasures} is what adds one.
 */
export function enter(
    sheet: Sheet,
    dur: Ratio | number,
    { at, item, pitches = [], position, staff = 0, voice = 0, chord = false }: {
        at?: Ratio | number;
        item?: number;
        pitches?: unknown[];
        position?: number;
        staff?: number;
        voice?: number;
        chord?: boolean;
    } = {},
): Sheet {
    const op: Op = { op: "enter", dur: ratio(dur), pitches, staff, voice, chord };
    if (at !== undefined) op.at = ratio(at);
    if (item !== undefined) op.item = item;
    if (position !== undefined) op.position = position;
    return apply(sheet, op);
}

/**
 * Divide an item into `num` equal values in its own time: a tuplet as long as
 * the item was, whose first value is the item and whose others are rests, to be
 * written over with {@link enter}. Nothing after it moves.
 *
 * `numbase` is how many of the values it is in the time of, chosen as notation
 * does without one: three in the time of two, five and seven in that of four.
 * An item of a tuplet divided is a tuplet inside it, to any depth.
 * `removeSpanner(sheet, "tuplet", first, last)` takes one away.
 */
export function tuplet(sheet: Sheet, id: number, num: number, numbase?: number): Sheet {
    const op: Op = { op: "tuplet", id, num };
    if (numbase !== undefined) op.numbase = numbase;
    return apply(sheet, op);
}

/**
 * The passage the items `ids` are, as a sheet of its own: the stretch from the
 * first to the last on the staves and in the voices they are in, a rest where
 * one between them is not named, and a tuplet whole. What a copy takes, and
 * {@link paste} writes.
 */
export function excerpt(sheet: Sheet, ids: number[]): Sheet {
    return apply(sheet, { op: "excerpt", ids });
}

/**
 * Write `passage` (a sheet, as {@link excerpt} gives one) over the score: what
 * it covers is replaced by its notes, its values and its marks, and **nothing
 * else moves** -- not {@link concat}, which adds time. A {@link tuplet} under
 * it goes whole, and a paste inside one starts where the tuplet does.
 *
 * `at` is whole notes from the start, without it `item` names the item whose
 * time it starts at, and with neither it is the start. `staff` takes its top
 * one; a passage of one line goes in `voice`, and one of several keeps the
 * voices it was taken from. What there is no room for, past the last measure
 * or under the last staff, is left out.
 */
export function paste(
    sheet: Sheet,
    passage: Sheet,
    { at, item, staff = 0, voice = 0 }: {
        at?: Ratio | number;
        item?: number;
        staff?: number;
        voice?: number;
    } = {},
): Sheet {
    const op: Op = { op: "paste", sheet: passage, staff, voice };
    if (at !== undefined) op.at = ratio(at);
    if (item !== undefined) op.item = item;
    return apply(sheet, op);
}

/**
 * Take an item out; everything after it moves earlier by its value.
 *
 * Not {@link silence} -- that leaves a rest and nothing moves. Confusing the two
 * is how a score comes out shorter than it was with no obvious sign of where.
 */
export function del(sheet: Sheet, id: number): Sheet {
    return apply(sheet, { op: "delete", id });
}

/**
 * Turn an item into a rest of the same length. Nothing moves, and it is still
 * the same item, so an id kept for it still names it.
 */
export function silence(sheet: Sheet, id: number): Sheet {
    return apply(sheet, { op: "silence", id });
}

/**
 * Give an item a different length, `dur` being what it lasts where it is:
 * {@link setValues} of one item.
 */
export function setDur(sheet: Sheet, id: number, dur: Ratio | number): Sheet {
    return apply(sheet, { op: "set_dur", id, dur: ratio(dur) });
}

/**
 * Give items other written values, each written again where it is, as
 * {@link enter} does: a longer one takes the place of what follows, up to the
 * end of the last measure, a shorter one leaves a rest, and nothing else moves.
 *
 * `values` is `[id, value]` pairs, a value being as it is written: `[1, 8]` for
 * an eighth of a triplet. Of several, each starts where it did, or where the one
 * before it now ends when that is later. What moves the rest of the music along
 * is {@link stretch}.
 */
export function setValues(sheet: Sheet, values: [number, Ratio | number][]): Sheet {
    return apply(sheet, {
        op: "set_values",
        values: values.map(([id, value]) => [id, ratio(value)]),
    });
}

/**
 * Give an item different pitches -- one for a note, several for a chord, none to
 * make it a rest. The value and the id are kept, so this is the same item newly
 * spelled rather than a replacement.
 */
export function setPitches(sheet: Sheet, id: number, pitches: unknown[]): Sheet {
    return apply(sheet, { op: "set_pitches", id, pitches });
}

/**
 * Tie an item into the one after it, or untie it.
 *
 * This is the tie you *write* -- the note goes on sounding through the next item.
 * The ties added where a value crosses a barline are made when the page is
 * written and are never stored, so the two compose.
 */
export function tie(sheet: Sheet, id: number, tied = true): Sheet {
    return apply(sheet, { op: "tie", id, tied });
}

/**
 * Move items to another voice on their staff, leaving rests where they were.
 *
 * How two lines written as one come apart: the items keep their ids and their
 * place in time, and a rest holds each gap open, so nothing around either line
 * moves. Throws when the items are not all in one voice.
 */
export function toVoice(sheet: Sheet, ids: number[], voice: number): Sheet {
    return apply(sheet, { op: "to_voice", ids, voice });
}

/** What {@link marks} takes. */
export interface MarkOptions {
    /** Articulations, by their MEI names (`stacc`, `acc`, `ten`, `marc`). */
    articulations?: string[];
    /** A dynamic written under the staff at this note (`pp`...`ff`). */
    dynamic?: string;
    /**
     * An ornament: `trill`, `mordent` or `turn` (one of `fermata` is read as
     * the fermata).
     */
    ornament?: string;
    /** A fermata over the note, beside whatever ornament it has. */
    fermata?: boolean;
    /** That this is a grace note: `acc` (acciaccatura) or `unacc`. */
    grace?: string;
    /** A forced stem direction, `up` or `down`. */
    stem?: string;
    /** How long it **sounds**, when that is not how long it is written. */
    sounding?: Ratio | number;
}

/**
 * What a note carries beyond its pitch and value.
 *
 * Every one of them is a fact about the note, not an instruction to the
 * engraver, which is what lets a player read them back. `sounding` is kept apart
 * from the written value because a page that shortened the value would be a
 * different rhythm.
 */
export function marks(options: MarkOptions = {}): unknown {
    const out: Record<string, unknown> = {};
    if (options.articulations?.length) out.articulations = options.articulations;
    for (const key of ["dynamic", "ornament", "grace", "stem"] as const) {
        if (options[key] !== undefined) out[key] = options[key];
    }
    if (options.fermata) out.fermata = true;
    if (options.sounding !== undefined) out.sounding = ratio(options.sounding);
    return out;
}

/**
 * Give an item the marks it carries ({@link marks}).
 *
 * It **replaces** rather than merges: reading the marks, changing one and
 * sending them back is two calls and no ambiguity, where a merge would leave no
 * way to remove a mark at all. Throws on a rest, which has nothing to
 * articulate.
 */
export function setMarks(sheet: Sheet, id: number, m: unknown): Sheet {
    return apply(sheet, { op: "set_marks", id, marks: m });
}

/**
 * Write something between two notes: `"slur"`, `"crescendo"` or
 * `"diminuendo"`.
 *
 * It cannot go on an item because it has two ends, so it goes on the sheet
 * beside the staves. Adding the same one twice changes nothing; naming an item
 * that is not there throws, because a hairpin that never appears with no reason
 * given is worse than an error. A slur's `join` says whether its notes sound as
 * one line with no new attack (`true`) or each attacked (`false`); given again,
 * it changes the slur already there.
 */
export function addSpanner(sheet: Sheet, kind: string, from: number, to: number, join?: boolean): Sheet {
    const op: Op = { op: "add_spanner", kind, from, to };
    if (join !== undefined) op.join = Boolean(join);
    return apply(sheet, op);
}

/**
 * Take back what {@link addSpanner} wrote. Removing one that is not there
 * changes nothing rather than throwing, since the state asked for holds.
 */
export function removeSpanner(sheet: Sheet, kind: string, from: number, to: number): Sheet {
    return apply(sheet, { op: "remove_spanner", kind, from, to });
}

/**
 * What is written on the page around the music, for {@link setHeader}.
 *
 * Every field is optional because most of them are most of the time: a score
 * built by operating on a motif is untitled until somebody names it, and that
 * is a state rather than something missing. `notes` are the footnotes, one line
 * each.
 *
 * Each field is written where the printed page puts it -- the title centred
 * with its subtitle under it, the lyricist and the translator on the left, the
 * composer and the arranger on the right, the copyright centred at the foot of
 * the first page, the footnotes at the foot on the left. `places` moves the
 * ones named: `{ composer: { region: "head", halign: "left", valign: "bottom",
 * pages: "all" } }` -- a region, a cell of its three by three and the pages;
 * `note` names every footnote.
 */
export function header(fields: HeaderFields = {}): HeaderFields {
    const out: HeaderFields = {};
    for (const key of [
        "title", "subtitle", "composer", "lyricist", "arranger", "translator", "copyright",
    ] as const) {
        if (fields[key]) out[key] = fields[key];
    }
    if (fields.notes && fields.notes.length > 0) out.notes = fields.notes.map(String);
    if (fields.places && Object.keys(fields.places).length > 0) out.places = { ...fields.places };
    return out;
}

/**
 * Move an item along the staff by `steps` **diatonic** places, up when positive
 * -- what dragging a note on the page is.
 *
 * The arrival takes the **key signature's** alteration for the letter it lands
 * on, which is what reading in a key means: dragging a note onto a B in E flat
 * gives a B flat, and nobody has to say so. That is the difference between this
 * and {@link transpose}, which moves by a named *interval* and keeps the
 * alteration the arithmetic implies.
 *
 * A chord moves whole, or only its pitch `pitch` -- its place among the
 * item's pitches, from 0 -- where one is named. Refused on a rest, which has
 * no pitch to move.
 */
export function moveSteps(sheet: Sheet, id: number, steps: number, pitch?: number): Sheet {
    return apply(sheet, pitch === undefined ? { op: "move_steps", id, steps } : { op: "move_steps", id, steps, pitch });
}

/**
 * Write what is above the music ({@link header}).
 *
 * It **replaces** rather than merges, as {@link setMarks} does: with a merge
 * there would be no way to clear a field at all, since an omitted one and an
 * emptied one look identical on the wire.
 */
export function setHeader(sheet: Sheet, fields: HeaderFields): Sheet {
    return apply(sheet, { op: "set_header", header: fields });
}

/**
 * Lay the score out on `page` -- `{ width, height, margins, staff }`: the paper
 * as it is turned and the margins (top, right, bottom, left) in tenths of a
 * millimetre, and the height of a five-line staff in hundredths -- or on
 * nothing anybody chose, with `null`.
 *
 * A4 upright is `{ width: 2100, height: 2970 }`; left out, the margins are half
 * an inch and the staff 7.2 mm. The setup is the document's: it is written into
 * the MEI and read back. A page the engraver could not take (a staff under
 * 3.6 mm, margins that leave nothing) is refused.
 */
export function setPage(sheet: Sheet, page: Record<string, unknown> | null): Sheet {
    return apply(sheet, { op: "set_page", page });
}

/**
 * Give `measure` (1-based) a right barline -- `"end"`, `"rptend"`,
 * `"rptboth"`, `"dbl"`, `"invis"` -- or open a repeat at it, `"rptstart"` (its
 * left barline, so a repeat can open the score); or `"single"`, which takes
 * the overrides back rather than storing one saying "ordinary".
 *
 * A repeat barline is **played** as it is drawn: the interpreter goes back to
 * where the repeat opens, once, and takes the endings by their pass. Writing
 * the passage out twice is {@link repeat}.
 */
export function setBarline(sheet: Sheet, measure: number, kind: string): Sheet {
    return apply(sheet, { op: "set_barline", measure, kind });
}

/**
 * Break the `"system"` or the `"page"` before `measure` (1-based); `"none"`
 * takes it back.
 *
 * This is layout, and it is an edit for the same reason a forced stem is one:
 * the engraver breaks lines wherever they fit, and a break somebody *chose* is
 * a statement about the page that no recomputation recovers.
 */
export function setBreak(sheet: Sheet, measure: number, kind: string): Sheet {
    return apply(sheet, { op: "set_break", measure, kind });
}

/**
 * Change the key from `measure` (1-based) on to `key`, a tonic name (`"D"`,
 * `"Bb"`); at measure 1 it is the score's own key, and `"none"` takes a change
 * back.
 */
export function setKey(sheet: Sheet, measure: number, key: string): Sheet {
    return apply(sheet, { op: "set_key", measure, key });
}

/**
 * Change the clef of `staff` at `at` -- whole notes from the start -- to `clef`
 * (`"G2"`, `"F4"`, `"C3"`); at the start it is the staff's own, and `"none"`
 * takes a change back.
 */
export function setClef(
    sheet: Sheet,
    at: Ratio | number,
    clef: string,
    { staff = 0 }: { staff?: number } = {},
): Sheet {
    return apply(sheet, { op: "set_clef", staff, at: ratio(at), clef });
}

/**
 * Mark measures `first` to `last` (1-based) as an ending played in the passes
 * `label` names (`"1"`, `"2"`, `"1, 2"`); an empty label takes back the endings
 * over them. The performance plays it out.
 */
export function setEnding(sheet: Sheet, first: number, last: number, label = ""): Sheet {
    return apply(sheet, { op: "set_ending", first, last, label });
}

/**
 * Put a navigation mark on `measure` (1-based): `"segno"`, `"coda"`, `"fine"`,
 * `"dacapo"`, `"dalsegno"` or `"tocoda"`; `"none"` takes its marks away. The
 * performance plays the jumps out.
 */
export function setMark(sheet: Sheet, measure: number, kind: string): Sheet {
    return apply(sheet, { op: "set_mark", measure, kind });
}

/**
 * Write `measure` (1-based) as a repeat of the one before: what that one holds
 * is written into it again and it is drawn as the measure-repeat sign. Off, it
 * keeps what it holds and is drawn as itself.
 */
export function setRepeat(sheet: Sheet, measure: number, on = true): Sheet {
    return apply(sheet, { op: "set_repeat", measure, on });
}

/**
 * Beam the notes `ids` otherwise than their measure does: `"join"`, one beam
 * from the first to the last; `"break"`, a beam that starts at each; `"none"`,
 * each with its flag; `"meter"`, as the measure gives them again.
 *
 * Every edit writes the beams the groups of a measure give
 * ({@link setBeamGroups}) and leaves a group where this wrote others as it is.
 */
export function beam(sheet: Sheet, ids: number[], how = "join"): Sheet {
    return apply(sheet, { op: "beam", ids: [...ids], how });
}

/**
 * Say the groups the measures are beamed by from `measure` (1-based) on, until
 * the next that says others or changes the meter: their lengths in order, each
 * a fraction of a whole note (`[3, 8]`), over again where they do not fill the
 * measure; an empty list for every note loose; `null` for what the meter gives,
 * which is a quarter each, or threes and then twos in a meter counted in
 * eighths.
 */
export function setBeamGroups(sheet: Sheet, measure: number, groups: Ratio[] | null = null): Sheet {
    const op: Op = { op: "set_beam_groups", measure };
    if (groups !== null) op.groups = groups;
    return apply(sheet, op);
}

/**
 * Draw runs of empty measures as one numbered rest each, as a part shows them
 * -- or each as itself.
 */
export function setMultirests(sheet: Sheet, on = true): Sheet {
    return apply(sheet, { op: "set_multirests", on });
}

/**
 * Say what `staff` is: how many `lines` it has (`1` for a percussion line, `5`
 * the ordinary), what it is called (`label`, and `abbr` after the first
 * system), and how many semitones it sounds from what it writes (`transpose`:
 * `-2` for a clarinet in B flat). What is left out stays.
 */
export function setStaff(
    sheet: Sheet,
    staff = 0,
    { lines, label, abbr, transpose }: {
        lines?: number;
        label?: string;
        abbr?: string;
        transpose?: number;
    } = {},
): Sheet {
    const op: Op = { op: "set_staff", staff };
    if (lines !== undefined) op.lines = lines;
    if (label !== undefined) op.label = label;
    if (abbr !== undefined) op.abbr = abbr;
    if (transpose !== undefined) op.transpose = transpose;
    return apply(sheet, op);
}

/**
 * Group the staves, whole: each group a `{first, last, symbol}` -- staves from
 * zero, joined by a `"brace"`, a `"bracket"` or a `"line"` -- and, where the
 * group is one instrument, its name `label` and short name `abbr`. None is
 * the default, a brace over several staves.
 */
export function setGroups(
    sheet: Sheet,
    groups: readonly {
        first: number;
        last: number;
        symbol: string;
        label?: string;
        abbr?: string;
    }[],
): Sheet {
    return apply(sheet, { op: "set_groups", groups: [...groups] });
}

/**
 * Write a tempo mark (`"tempo"`, with its speed `bpm` in quarter notes a
 * minute), a direction (`"dir"`) or a rehearsal mark (`"reh"`) at the item
 * `on`, which may be a rest. It replaces one of its kind there. A tempo mark is
 * the tempo the score is played at from where it is heard.
 */
export function addControl(
    sheet: Sheet,
    kind: string,
    on: number,
    text = "",
    { bpm }: { bpm?: number } = {},
): Sheet {
    const op: Op = { op: "add_control", kind, on, text };
    if (bpm !== undefined) op.bpm = bpm;
    return apply(sheet, op);
}

/** Take back what {@link addControl} wrote at `on`. */
export function removeControl(sheet: Sheet, kind: string, on: number): Sheet {
    return apply(sheet, { op: "remove_control", kind, on });
}
