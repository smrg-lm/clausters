/**
 * The multitrack: tracks, take lanes, regions, automation and markers.
 *
 * Private: the names are `clausters/document`'s.
 *
 * @module
 */

import {
    JsMultitrack,
    editingDefaultTempo,
    mixerPorts,
} from "../core/clausters_core_web.js";
import { TempoMap } from "../base/time.ts";
import { quads } from "../defs/ugens/env.ts";
import type { Curve as CurveSpec, PointsLike } from "../defs/ugens/env.ts";
import { resolveServer } from "../defs/wire.ts";
import { requireCore } from "../base/core.ts";
import { UndoHistory, contexts, keyOf } from "./history.ts";

import { type Extra, num, readWhole, unknownFields, documentValueOf, writeValue } from "./format.ts";
import { Meter, Span, Tempo } from "./timeline.ts";


/**
 * **The channel strip's ports** and what each is: a list of `{ name, domain,
 * unit, min, max, initial }` (and `values` on a stepped port), in the order a
 * header shows them -- gain, pan, width, mute.
 *
 * Every port of a track's or a region's strip is a curve target
 * ({@link Curves.add}): `domain` says what a curve of it may be (a
 * `"toggle"`'s only steps), and `min` and `max` the range a control of it turns
 * through. One table, the shared core's, which every client reads.
 */
export function stripPorts(): Extra[] {
    requireCore("stripPorts");
    return JSON.parse(mixerPorts()) as Extra[];
}

/**
 * **The window a multitrack is open in**, as the multitrack sees it: the
 * multitrack editor, which a change made through the multitrack's objects
 * is forwarded to.
 *
 * @internal
 */
export interface WindowOver {
    /** Whether the window is gone. */
    readonly closed: boolean;
    /** The window's history. */
    readonly history: WindowHistory;
    /** A change made here, `current` the edit that puts it back, as an edit of the window's. */
    forward(intent: Extra, label: string, taken: { current?: unknown; version?: number }): void;
}

/**
 * **The window's history, as a page's multitrack reads it** while the
 * multitrack application has it open: the undo order the window walks,
 * which the page's changes are entries of. Its steps and its reads are
 * promises, since the window's history is in the host's process.
 */
export interface WindowHistory {
    /** Runs `run`, and makes every change inside it **one** entry, labelled `label`. */
    entry<T>(label: string, run: () => T): T;
    /** Steps back over the last entry -- a page's or a window's -- and resolves whether anything moved. */
    undo(): Promise<boolean>;
    /** Steps forward again after `undo`; whether anything moved. */
    redo(): Promise<boolean>;
    /** Goes to the state after `state` of its entries, in one step; whether anything moved. */
    goToState(state: number): Promise<boolean>;
    /** Whether there is an entry to step back over. */
    canUndo(): Promise<boolean>;
    /** Whether there is an undone entry to step forward into. */
    canRedo(): Promise<boolean>;
    /** What an undo would take back, as a menu names it. */
    undoLabel(): Promise<string | null>;
    /** What a redo would bring back. */
    redoLabel(): Promise<string | null>;
    /** Its entries, oldest first, the ones undone last. */
    entries(): Promise<string[]>;
    /** How many of its entries are done. */
    state(): Promise<number>;
}

/**
 * **A region's fade**: how long it lasts, in seconds, and the shape of the one
 * envelope segment it is.
 *
 * A region's two fades make a trapezoid over its box -- from silence to full
 * level, full level, back to silence -- and each sloped side is a segment like
 * any other envelope's: `shape` is one of the names an `Env` segment takes
 * (`"lin"`, `"exp"`, `"sin"`, `"wel"`, `"curve"` ...) and `curve` the
 * curvature for `"curve"`. The default is `"wel"`, **equal power**: quick at
 * first and slow at the end of a rise, so a fade out against a fade in of the
 * same length keeps the summed power constant.
 */
export class Fade {
    length: number;
    shape: string;
    curve: number;
    /**
     * Whether the fade is the half of a **crossfade** the multitrack made where
     * two regions overlap, rather than one a person drew.
     */
    crossfade: boolean;
    /**
     * Whether the fade is the edge a **cut** left, a butt edge while the
     * other half reads on beside it and gone once it does not.
     */
    cut: boolean;

    constructor(length: number, shape = "wel", curve = 0.0, crossfade = false, cut = false) {
        this.length = length;
        this.shape = shape;
        this.curve = curve;
        this.crossfade = crossfade;
        this.cut = cut;
    }

    write(): Extra {
        return writeValue("fade", {
            length: this.length,
            shape: this.shape,
            curve: this.curve,
            crossfade: this.crossfade,
            cut: this.cut,
        });
    }

    static read(written: Extra): Fade {
        const whole = readWhole("fade", written);
        return new Fade(
            num(whole.length),
            String(whole.shape),
            num(whole.curve),
            whole.crossfade === true,
            whole.cut === true,
        );
    }
}

/**
 * **One effect of a chain**: a def, the values of its controls and whether it
 * is bypassed -- on a track, a region or the master.
 *
 * To the server a def is a plugin, so `defName` names a SynthDef, a FaustDef,
 * a GraphDef or a hosted plugin's def by its name in the def store, whatever
 * its family. `values` are its controls' values by name; a control not there
 * is at the def's default. A bypassed effect is heard as what it is given,
 * faded so it does not click, and paused. `id` names it **in its chain**, so
 * a curve over one of its controls (`owner: "fx/<id>"`) still names it after
 * a reorder; `0` is a new one, which a chain written gives the next free id.
 * `state` is a plugin's own state, opaque, and `plugin`, where the def is a
 * hosted plugin's, what makes the def again (its binary, id, ports and
 * starting state), so a multitrack opened where the def was never made makes
 * it. `sidechain` is the id of the bus its def's second input of audio listens
 * to, where it has one; without it the effect listens to what it is given.
 */
export class Effect {
    defName: string;
    values: Record<string, number>;
    bypass: boolean;
    name: string | undefined;
    id: number;
    state: unknown;
    plugin: Extra | undefined;
    sidechain: number | undefined;

    constructor(
        defName: string,
        options: {
            values?: Record<string, number>;
            bypass?: boolean;
            name?: string;
            id?: number;
            state?: unknown;
            plugin?: Extra;
            sidechain?: number;
        } = {},
    ) {
        this.defName = defName;
        this.values = Object.fromEntries(Object.entries(options.values ?? {}).map(([k, v]) => [k, Number(v)]));
        this.bypass = options.bypass ?? false;
        this.name = options.name;
        this.id = options.id ?? 0;
        this.state = options.state;
        this.plugin = options.plugin;
        this.sidechain = options.sidechain;
    }

    write(): Extra {
        const out: Extra = { id: this.id, def: this.defName };
        if (this.name !== undefined) out.name = this.name;
        if (Object.keys(this.values).length > 0) out.values = { ...this.values };
        if (this.bypass) out.bypass = true;
        if (this.sidechain !== undefined) out.sidechain = this.sidechain;
        if (this.state !== undefined && this.state !== null) out.state = this.state;
        if (this.plugin !== undefined) out.plugin = this.plugin;
        return out;
    }

    static read(written: Extra): Effect {
        return new Effect(String(written.def), {
            values: (written.values as Record<string, number> | undefined) ?? {},
            bypass: written.bypass === true,
            name: written.name as string | undefined,
            id: num(written.id ?? 0),
            state: written.state,
            plugin: written.plugin as Extra | undefined,
            ...(typeof written.sidechain === "number" ? { sidechain: written.sidechain } : {}),
        });
    }
}

/**
 * **A chain as the multitrack is told it**: each effect written, a new one
 * (`id` `0`) given the next id the chain has free.
 */
export function writeChain(effects: Iterable<Effect>): Extra[] {
    const list = [...effects];
    let next = list.reduce((m, e) => Math.max(m, Number(e.id)), 0) + 1;
    return list.map((effect) => {
        if (!effect.id) effect.id = next++;
        return effect.write();
    });
}

/** A chain read back from what {@link writeChain} wrote. */
export function readChain(written: unknown): Effect[] {
    return ((written as Extra[] | undefined) ?? []).map((e) => Effect.read(e));
}

/**
 * **A bus of the session**: what tracks' outputs and sends write and a track
 * fed by it reads -- a bus track, a return. `id` names it wherever it is read or
 * written; `channels` is its width, and a track fed by it is as wide.
 */
export class Bus {
    id: number;
    channels: number;
    name: string | undefined;

    constructor(id: number, channels = 2, name?: string) {
        this.id = id;
        this.channels = channels;
        this.name = name;
    }

    write(): Extra {
        const out: Extra = { id: this.id, channels: this.channels };
        if (this.name !== undefined) out.name = this.name;
        return out;
    }

    static read(written: Extra): Bus {
        return new Bus(num(written.id), num(written.channels ?? 2), written.name as string | undefined);
    }
}

/**
 * **One send of a track**: its signal carried to the bus `to` (a bus id) at
 * its own `level`, `pan` and mute. `tap` is where it reads the track:
 * `"pre_effects"`, `"pre_fader"` or `"post_fader"` (the default). `id` names
 * it in its track, which a curve over one of its ports names
 * (`owner: "send/<id>"`); `0` is a new one, which the track gives its next
 * free id.
 */
export class Send {
    to: number;
    tap: string;
    level: number;
    pan: number;
    muted: boolean;
    id: number;

    constructor(
        to: number,
        options: { tap?: string; level?: number; pan?: number; muted?: boolean; id?: number } = {},
    ) {
        this.to = to;
        this.tap = options.tap ?? "post_fader";
        this.level = options.level ?? 1;
        this.pan = options.pan ?? 0;
        this.muted = options.muted ?? false;
        this.id = options.id ?? 0;
    }

    write(): Extra {
        const out: Extra = { id: this.id, to: this.to };
        if (this.tap !== "post_fader") out.tap = this.tap;
        if (this.level !== 1) out.level = this.level;
        if (this.pan !== 0) out.pan = this.pan;
        if (this.muted) out.muted = true;
        return out;
    }

    static read(written: Extra): Send {
        return new Send(num(written.to), {
            tap: (written.tap as string | undefined) ?? "post_fader",
            level: num(written.level ?? 1),
            pan: num(written.pan ?? 0),
            muted: written.muted === true,
            id: num(written.id ?? 0),
        });
    }
}

/**
 * **A link set**: tracks that share attributes -- an edit link, a mix link
 * or a VCA. `members` are track ids. `edit` shares the selection, so a box
 * held on one member holds the boxes of the others over the same time,
 * `height` their rows' height in a window and `lanes` their take lanes shown
 * in a window; `mix` names what a member moved
 * moves on the others (`"gain"`, `"pan"`, `"mute"`, `"solo"`, `"sends"`, a
 * send's level and mute onto the members' sends to the same bus, and
 * `"inserts"`, a control of an effect onto the effect at the same place of
 * each member's chain when it is of the same def), by the same offset when
 * `relative` and to the same value when not, a control always to the same
 * value. `vca` names the track of its VCA, whose fader, mute and curve scale the
 * members' gain without moving their faders. `active` off keeps the set and
 * stops what it shares.
 */
export class LinkSet {
    id: number;
    members: number[];
    edit: boolean;
    mix: string[];
    relative: boolean;
    vca: number | undefined;
    active: boolean;
    name: string | undefined;
    height: boolean;
    lanes: boolean;

    constructor(
        id: number,
        members: number[] = [],
        options: {
            edit?: boolean;
            mix?: string[];
            relative?: boolean;
            vca?: number;
            active?: boolean;
            name?: string;
            height?: boolean;
            lanes?: boolean;
        } = {},
    ) {
        this.id = id;
        this.members = members;
        this.edit = options.edit ?? false;
        this.mix = options.mix ?? [];
        this.relative = options.relative ?? true;
        this.vca = options.vca;
        this.active = options.active ?? true;
        this.name = options.name;
        this.height = options.height ?? false;
        this.lanes = options.lanes ?? false;
    }

    write(): Extra {
        const out: Extra = { id: this.id, members: [...this.members] };
        if (this.name !== undefined) out.name = this.name;
        const edit = [
            ...(this.edit ? ["selection"] : []),
            ...(this.height ? ["height"] : []),
            ...(this.lanes ? ["lanes"] : []),
        ];
        if (edit.length > 0) out.edit = edit;
        if (this.mix.length > 0) out.mix = [...this.mix];
        if (!this.relative) out.relative = false;
        if (this.vca !== undefined) out.vca = this.vca;
        if (!this.active) out.active = false;
        return out;
    }

    static read(written: Extra): LinkSet {
        return new LinkSet(num(written.id), ((written.members as number[] | undefined) ?? []).map(num), {
            edit: ((written.edit as string[] | undefined) ?? []).includes("selection"),
            mix: [...((written.mix as string[] | undefined) ?? [])],
            relative: written.relative !== false,
            vca: written.vca === undefined || written.vca === null ? undefined : num(written.vca),
            active: written.active !== false,
            name: written.name as string | undefined,
            height: ((written.edit as string[] | undefined) ?? []).includes("height"),
            lanes: ((written.edit as string[] | undefined) ?? []).includes("lanes"),
        });
    }
}

/**
 * **A section**: a named span of the timeline (an intro, a verse), in seconds
 * from `start` to `end`. What it is for is rearranging: copied with
 * everything it covers (`MultitrackEditor.copySection`), deleted with
 * it, and played in an order by the multitrack's `chain`.
 */
export class Section {
    id: number;
    start: number;
    end: number;
    name: string | undefined;

    constructor(id: number, start: number, end: number, name?: string) {
        this.id = id;
        this.start = start;
        this.end = end;
        this.name = name;
    }

    write(): Extra {
        const out: Extra = { id: this.id, span: { start: this.start, end: this.end } };
        if (this.name !== undefined) out.name = this.name;
        return out;
    }

    static read(written: Extra): Section {
        const span = (written.span as Extra | undefined) ?? {};
        return new Section(num(written.id), num(span.start ?? 0), num(span.end ?? 0), written.name as
            | string
            | undefined);
    }
}

/**
 * **A mix snapshot**: what each strip was set to when it was taken -- `strips`
 * a list of `{track, level, pan, width, muted, soloed, sends, effects}`,
 * `master` the master's `{level, pan, effects}` -- recalled whole or by
 * attribute as one edit (`MultitrackEditor.recallSnapshot`).
 */
export class Snapshot {
    id: number;
    name: string | undefined;
    strips: Extra[];
    master: Extra;

    constructor(id: number, options: { name?: string; strips?: Extra[]; master?: Extra } = {}) {
        this.id = id;
        this.name = options.name;
        this.strips = options.strips ?? [];
        this.master = options.master ?? {};
    }

    write(): Extra {
        const out: Extra = {
            id: this.id,
            strips: this.strips.map((s) => ({ ...s })),
            master: { ...(Object.keys(this.master).length > 0 ? this.master : { level: 1 }) },
        };
        if (this.name !== undefined) out.name = this.name;
        return out;
    }

    static read(written: Extra): Snapshot {
        return new Snapshot(num(written.id), {
            name: written.name as string | undefined,
            strips: ((written.strips as Extra[] | undefined) ?? []).map((s) => ({ ...s })),
            master: { ...((written.master as Extra | undefined) ?? {}) },
        });
    }
}

/**
 * **A curve region**: a span of a track's curve that is an object, from
 * `start` to `end` in seconds. The points are the curve's; a region names the
 * span they are in. Regions with the same `link` share the hand's edits of
 * their points; `undefined` is independent.
 */
export class CurveRegion {
    id: number;
    start: number;
    end: number;
    link: number | undefined;
    name: string | undefined;

    constructor(id: number, start: number, end: number, options: { link?: number; name?: string } = {}) {
        this.id = id;
        this.start = start;
        this.end = end;
        this.link = options.link;
        this.name = options.name;
    }

    static read(written: Extra): CurveRegion {
        const link = written.link;
        return new CurveRegion(num(written.id), num(written.start ?? 0), num(written.end ?? 0), {
            link: link === undefined || link === null ? undefined : num(link),
            name: written.name as string | undefined,
        });
    }
}

/** **Sends as a track is told them**: a new one given the next free id. */
function writeSends(sends: Iterable<Send>): Extra[] {
    const list = [...sends];
    let next = list.reduce((m, s) => Math.max(m, Number(s.id)), 0) + 1;
    return list.map((send) => {
        if (!send.id) send.id = next++;
        return send.write();
    });
}

/**
 * **The multitrack's master**: what every track's output sums into, its
 * fader, its balance and its chain of effects -- a view of the multitrack's,
 * never a copy.
 */
export class Master {
    readonly #multitrack: Multitrack;

    /** @internal */
    constructor(multitrack: Multitrack) {
        this.#multitrack = multitrack;
    }

    #written(): Extra {
        return { ...((this.#multitrack.write().master as Extra | undefined) ?? {}) };
    }

    /** **Its fader**, as a linear gain: the last stage of every track. */
    get level(): number {
        return num(this.#written().level ?? 1);
    }

    set level(value: number) {
        this.#multitrack.setParameter("master/gain", value, "set the master's level");
    }

    /** Its balance, `-1` to `1`, over a stereo master. */
    get pan(): number {
        return num(this.#written().pan ?? 0);
    }

    set pan(value: number) {
        this.#multitrack.setParameter("master/pan", value, "set the master's pan");
    }

    /**
     * **Its effects**, in the order they process it. Setting the list is one
     * edit, which one undo puts back.
     */
    get effects(): Effect[] {
        const master = (this.#multitrack.write().master as Extra | undefined) ?? {};
        return readChain(master.effects);
    }

    set effects(effects: Iterable<Effect>) {
        this.#multitrack.editIntent(
            { intent: "seteffects", owner: "master", effects: writeChain(effects) },
            "set the master's effects",
        );
    }
}

/**
 * What fills a region: a **window** onto a source.
 *
 * Not the clipboard's content, which is what was *copied*. Two nouns in two
 * modules, each the right word where it stands: this one is a region's
 * `content` field, and the format tags it `fill`.
 *
 * One class with a `fill` saying which shape it is, because that is how the
 * format writes it. A window is the one fill this build knows; any other is
 * carried whole and written back as it came, so a file a newer writer saved
 * is not lost by passing through here.
 *
 * A window carries its `playrate` (a property of *this* placement: two regions
 * over one source may play it at two rates) and the `args` of **this**
 * evaluation, for a window onto something generated -- a function placed twice
 * is two evaluations, possibly with different arguments, and the document
 * carries them without reading them.
 */
export class Content {
    fill: string;
    window?: Extra;
    playrate: number;
    args?: unknown;
    other?: Extra;
    /**
     * Whether the window **wraps**: past the end of the source it begins again,
     * and before the beginning it shows the source's own tail. What a box longer
     * than what it reads means -- the alternative being that it simply stops,
     * which is what a box that does not loop does. A property of *this*
     * placement, like `playrate`: two regions over one recording may loop and
     * not loop.
     */
    looping: boolean;

    constructor(fill: string, fields: Partial<Content> = {}) {
        this.fill = fill;
        this.window = fields.window;
        this.playrate = fields.playrate ?? 1;
        this.args = fields.args;
        this.other = fields.other;
        this.looping = fields.looping ?? false;
    }

    /**
     * A window onto a source: `{ source, start, duration }`, the source being
     * one of the file's table.
     *
     * `duration` is how much of the source the window **reaches** -- the whole
     * take, or the sum of a join's segments -- and not how much the region
     * shows: the region's own `length` says that, and a trim that hides part of
     * the source leaves `duration` alone so the edge can be pulled back.
     */
    static onto(
        window: Extra,
        options: { playrate?: number; args?: unknown; looping?: boolean } = {},
    ): Content {
        return new Content("window", {
            window,
            playrate: options.playrate ?? 1,
            args: options.args,
            looping: options.looping ?? false,
        });
    }

    write(): Extra {
        if (this.fill === "window" && this.other === undefined) {
            const out: Extra = { fill: "window", window: this.window, playrate: this.playrate, loop: this.looping };
            if (this.args !== undefined) out.args = this.args;
            return writeValue("content", out);
        }
        // A fill this build does not know, carried whole.
        return writeValue("content", { ...(this.other ?? {}) });
    }

    static read(written: Extra): Content {
        const answer = documentValueOf("read", "content", written);
        const whole = answer.value;
        if (answer.unknown) {
            // A fill this build does not know, or a window the crate cannot
            // read: carried whole.
            return new Content(String(whole.fill), { other: { ...whole } });
        }
        return new Content("window", {
            window: whole.window as Extra,
            playrate: num(whole.playrate),
            args: whole.args,
            looping: whole.loop === true,
        });
    }
}

export function cratePoints(points: PointsLike, curve?: CurveSpec | readonly CurveSpec[]): Extra[] {
    return quads(points, curve).map(([at, value, shape, curvature]) => ({
        at,
        value,
        data: { shape, curve: curvature },
    }));
}

/**
 * The document's points back as the flat `[t, v, shape, curve, ...]` quads the
 * `bpf` view and a curve both speak -- the other direction.
 *
 * A point that says nothing about its segment is linear, which is what a curve
 * drawn somewhere that has no shapes means.
 */
export function flatPoints(
    points: readonly { at?: unknown; value?: unknown; data?: unknown }[],
): number[] {
    const out: number[] = [];
    for (const point of points) {
        const data = (point.data ?? {}) as { shape?: number; curve?: number };
        out.push(
            Number(point.at ?? 0.0),
            Number(point.value ?? 0.0),
            Math.trunc(Number(data.shape ?? 1)),
            Number(data.curve ?? 0.0),
        );
    }
    return out;
}

/** A point of a curve as a script may spell it: the document's, or `[at, value]`. */
export type PointLike = Extra | readonly [number, number];

/** Points as the document writes them: a pair becomes `{at, value}`. */
function documentPoints(points: Iterable<PointLike>): Extra[] {
    return [...points].map((point) =>
        Array.isArray(point)
            ? { at: Number(point[0]), value: Number(point[1]) }
            : { ...(point as Extra) },
    );
}

/**
 * What holds a curve that is not a free value -- a sequence and the event id
 * or `null`, a multitrack and the track or the region -- which reads a curve
 * for its view, writes it back and removes it.
 *
 * @internal
 */
export interface CurveHolder {
    /** Curve `id` as written, while `scope` holds it; `null` when it does not. */
    writtenCurve(scope: never, id: number): Extra | null;
    /** Writes a curve whole, and answers its id. */
    writeCurve(scope: never, written: Extra, label: string): number;
    /** Removes curve `id` from `scope`. */
    removeCurve(scope: never, id: number): void;
}

/** What plays a channel's curve: a `Server`, or what stands where one would. */
interface CurveDestination {
    playAutomation(curve: Automation): number | null;
    curves?: { stop(curve: number): void };
}

/** The fields a curve writes under their own names. */
const CURVE_FIELDS = ["id", "target", "name", "points", "visible", "enabled", "trim", "regions",
    "extra"];

/**
 * A curve over one parameter, in its holder's time.
 *
 * `target` says **what this automates** in the client's terms and is never read
 * here -- a control name, a bus, a plugin's parameter index -- the same door a
 * leaf's configuration is, and for the same reason. The points are `{at, value,
 * data}`, the shape the document's points vocabulary carries; `[at, value]`
 * pairs are read as such points. What `at` counts is the holder's: seconds on
 * a {@link Track}, seconds from the region's start on a {@link Region}, beats
 * on an `EventSequence`, beats from the note's start on one of its events.
 *
 * **One class, free or held.** Built by a script, a curve is a **value** that
 * nothing holds. Added to a holder -- a sequence or one of its events
 * (`seq.automation.add`, `event.automation.add`), a track or a region of a
 * multitrack (`track.automation.add`, `region.automation.add`) -- it is a
 * **live view** of the curve the holder keeps: reading a field asks the
 * holder, so it reads what an editor left there, writing one writes the curve
 * back, and the same curve read twice is the same object. A curve its holder
 * no longer keeps -- removed, or undone away -- is **detached**:
 * {@link Automation.held} is `false` and reading it throws, until an undo
 * brings it back.
 */
export class Automation {
    #holder: [CurveHolder, unknown] | null = null;
    #id: number;
    #value: {
        target?: unknown;
        name?: string;
        points: Extra[];
        visible: boolean;
        enabled: boolean;
        trim: boolean;
        extra: Extra;
    } | null;

    constructor(fields: {
        target?: unknown;
        points?: Iterable<PointLike>;
        name?: string;
        visible?: boolean;
        enabled?: boolean;
        trim?: boolean;
        extra?: Extra;
        id?: number;
    } = {}) {
        this.#id = Math.trunc(fields.id ?? 0);
        this.#value = {
            target: fields.target,
            name: fields.name,
            points: documentPoints(fields.points ?? []),
            visible: fields.visible ?? false,
            enabled: fields.enabled ?? true,
            trim: fields.trim ?? false,
            extra: { ...(fields.extra ?? {}) },
        };
    }

    /** The view of curve `id` that `holder` keeps in `scope`. @internal */
    static heldBy(holder: CurveHolder, scope: unknown, id: number): Automation {
        const curve = new Automation({ id });
        curve.bind(holder, scope, id);
        return curve;
    }

    /** Becomes the view of curve `id` the holder now keeps. @internal */
    bind(holder: CurveHolder, scope: unknown, id: number): void {
        this.#holder = [holder, scope];
        this.#id = Math.trunc(id);
        this.#value = null;
    }

    /** This curve as a lane of an {@link Area}: a track's curve only. @internal */
    areaLane(): Extra {
        const scope = this.#holder?.[1] as [string, number] | undefined;
        if (scope === undefined || scope[0] !== "track") {
            throw new Error("clausters: a lane of an area is a track's content or one of its curves");
        }
        return { track: scope[1], curve: this.#id };
    }

    /** @internal */
    get holder(): [CurveHolder, unknown] | null {
        return this.#holder;
    }

    /**
     * The structure that holds the curve -- a sequence, a multitrack -- whose
     * history it shares (`Editing.of`), or `null` for a free value.
     *
     * @internal
     */
    get historyOwner(): object | null {
        return this.#holder === null ? null : this.#holder[0];
    }

    // ---- the fields ----

    #written(): Extra {
        if (this.#holder === null) {
            const value = this.#value!;
            return { id: this.#id, ...value, points: [...value.points] };
        }
        const [holder, scope] = this.#holder;
        const found = holder.writtenCurve(scope as never, this.#id);
        if (found === null) throw new Error("its holder no longer keeps this curve");
        return found;
    }

    /**
     * Writes one field: into the value, or -- for a held curve -- the whole
     * curve back into its holder, which keeps its id.
     */
    /** The curve's fields: held, read whole, so only what says none is absent. */
    #fields(): Extra {
        return this.#holder === null ? this.#written() : readWhole("automation", this.#written());
    }

    #write(name: string, value: unknown): void {
        if (this.#holder === null) {
            (this.#value as Record<string, unknown>)[name] = value;
            return;
        }
        let written: Extra = { ...this.#written() };
        if (name === "extra") {
            written = Object.fromEntries(Object.entries(written).filter(([k]) => CURVE_FIELDS.includes(k)));
            Object.assign(written, value as Extra);
        } else {
            written[name] = value;
        }
        const [holder, scope] = this.#holder;
        holder.writeCurve(scope as never, written, "edit a curve");
    }

    /**
     * Removes the curve from what holds it. This object is left detached, and
     * an undo that brings the curve back brings it back too. A free curve is
     * held by nothing, so there is nothing to remove it from: that throws.
     */
    remove(): void {
        if (this.#holder === null) throw new Error("a free curve is held by nothing");
        this.#written();
        const [holder, scope] = this.#holder;
        holder.removeCurve(scope as never, this.#id);
    }

    /**
     * Whether something holds the curve: `false` for a free value, and for a
     * view whose curve was removed.
     */
    get held(): boolean {
        if (this.#holder === null) return false;
        try {
            this.#written();
            return true;
        } catch {
            return false;
        }
    }

    /** The curve's identity in its holder; `0` for a value nothing holds yet. */
    get id(): number {
        return this.#id;
    }

    set id(value: number) {
        if (this.#holder !== null) throw new Error("a held curve keeps the id its holder gave it");
        this.#id = Math.trunc(value);
    }

    /** What the curve drives, in its holder's vocabulary. */
    get target(): unknown {
        return this.#written().target ?? undefined;
    }

    set target(value: unknown) {
        this.#write("target", value);
    }

    /**
     * **The port the curve drives**, on a track or a region: `"gain"`,
     * `"pan"`, `"width"`, `"mute"` ({@link stripPorts}) -- the target's
     * `port`, or `null` for a target that names none.
     */
    get port(): string | null {
        const target = this.target;
        if (target === null || typeof target !== "object") return null;
        const port = (target as Extra).port;
        return typeof port === "string" ? port : null;
    }

    /** What a reader calls the curve. */
    get name(): string | undefined {
        return (this.#written().name as string | null | undefined) ?? undefined;
    }

    set name(value: string | undefined) {
        this.#write("name", value);
    }

    /**
     * The points, `{at, value, data}`, in order. A copy: change a curve by
     * assigning its points, or with {@link Automation.setPoints}.
     */
    get points(): Extra[] {
        return [...(this.#fields().points as Extra[])];
    }

    set points(value: Iterable<PointLike>) {
        this.#write("points", documentPoints(value));
    }

    /**
     * Whether the curve is shown. The **view's**, and kept here because which
     * curves a person had open is part of reopening the work as they left it.
     */
    get visible(): boolean {
        return this.#fields().visible === true;
    }

    set visible(value: boolean) {
        this.#write("visible", Boolean(value));
    }

    /**
     * Whether the curve is being applied. A curve can be kept and switched off
     * without being deleted, which is what an arm or a bypass is.
     */
    get enabled(): boolean {
        return this.#fields().enabled === true;
    }

    set enabled(value: boolean) {
        this.#write("enabled", Boolean(value));
    }

    /**
     * **Whether it is a trim curve**: its values are added to the curve of the
     * same target -- in decibels over a gain, as an offset otherwise -- so a
     * level is adjusted over existing automation without rewriting it
     * (`MultitrackEditor.coalesceTrims` folds it in).
     */
    get trim(): boolean {
        return this.#fields().trim === true;
    }

    set trim(value: boolean) {
        this.#write("trim", Boolean(value));
    }

    /**
     * **Its curve regions**: spans of it that are objects, made, copied, linked
     * and dissolved by `MultitrackEditor`'s curve region verbs.
     */
    get regions(): CurveRegion[] {
        return ((this.#fields().regions as Extra[] | undefined) ?? []).map((r) => CurveRegion.read(r));
    }

    /** Fields a newer writer wrote, carried as they are. */
    get extra(): Extra {
        const written = this.#written();
        if (this.#holder === null) return { ...(written.extra as Extra) };
        return unknownFields(written, ...CURVE_FIELDS);
    }

    set extra(value: Extra) {
        this.#write("extra", { ...value });
    }

    // ---- the curve protocol ----

    /**
     * The curve as the flat `[t, v, shape, curve, ...]` break points the `bpf`
     * view and a `"points"` event speak -- the curve protocol `gui.edit` opens
     * a curve by, shared with `Env` and `Bpf`.
     *
     * A point that says nothing about its segment is linear, which is what a
     * curve drawn somewhere that has no shapes means.
     */
    toPoints(): number[] {
        return flatPoints(this.points);
    }

    /**
     * Take the curve's break points from a break-point list, in place -- the
     * other half of {@link Automation.toPoints}, and what an editor writes back
     * through. Reads every spelling {@link quads} does, curve names included.
     *
     * The shape of each segment travels in the point's own `data`, which the
     * document crate carries and never reads.
     */
    setPoints(points: PointsLike, curve?: CurveSpec | readonly CurveSpec[]): this {
        this.points = cratePoints(points, curve);
        return this;
    }

    // ---- as a channel's curve ----

    #playing: [CurveDestination, number] | null = null;

    /**
     * **Plays it as a channel's curve** on `destination` (the ambient server
     * when omitted): from now on it sets the control its `target` names on
     * the notes of its channel -- `{ control: "amp", channel: 0 }`, or every
     * channel without one -- those sounding and those to come, its points
     * counted in beats from this moment, and it holds its last value past its
     * end (`Server.playAutomation`).
     *
     * The timeline-item protocol, so a curve is placed on a `Timeline` like
     * an event. A note's own curve is not played: it is the event's
     * (`new Event({ automation: [curve] })`). Returns the curve, whose `stop`
     * ends it.
     */
    play(destination?: unknown): this {
        const target = (destination ?? resolveServer()) as Partial<CurveDestination>;
        if (typeof target?.playAutomation !== "function") {
            throw new TypeError(
                "a curve plays on a server, where it sets a control of the notes of its "
                    + `channel; ${(target as object | null)?.constructor?.name ?? typeof target} `
                    + "does not play one",
            );
        }
        if (this.enabled) {
            this.stop();
            const made = target.playAutomation(this);
            this.#playing = made === null ? null : [target as CurveDestination, made];
        }
        return this;
    }

    /**
     * Stops it as a channel's curve: the notes it reached keep the last value
     * it set. Nothing when it is not playing.
     */
    stop(): void {
        const playing = this.#playing;
        this.#playing = null;
        playing?.[0].curves?.stop(playing[1]);
    }

    // ---- as data ----

    write(): Extra {
        const written: Extra = { ...this.#written() };
        if (this.#holder === null) {
            const { extra, ...fields } = written;
            return writeValue("automation", { ...fields, ...(extra as Extra), id: this.#id });
        }
        return writeValue("automation", { ...written, id: this.#id });
    }

    static read(written: Extra): Automation {
        const whole = readWhole("automation", written);
        return new Automation({
            id: num(whole.id),
            target: whole.target,
            name: whole.name as string | undefined,
            points: [...(whole.points as Extra[])],
            visible: whole.visible === true,
            enabled: whole.enabled === true,
            extra: unknownFields(whole, "id", "name", "target", "points", "visible", "enabled"),
        });
    }
}

/**
 * **An object that stands for one structure of a multitrack**: the multitrack
 * and the structure's id, never a copy. Reading a field asks the multitrack, so
 * it reads what an editor left there; writing one is an edit in the
 * multitrack's vocabulary. The same structure read twice is the same object
 * (the multitrack keeps an identity map), and one the multitrack no longer
 * holds -- removed, or undone away -- is **detached**: `held` is `false` and
 * reading it throws, until an undo brings it back.
 */
abstract class Held {
    /** @internal */
    readonly owner: Multitrack;
    /** @internal */
    readonly ident: number;

    /** @internal */
    constructor(owner: Multitrack, id: number) {
        this.owner = owner;
        this.ident = Math.trunc(id);
    }

    /** The door's verb that reads one of these, and what it is called. */
    protected abstract get verb(): string;
    protected abstract get noun(): string;

    /**
     * What the door answers for this structure; throws when it is gone.
     * `whole` answers it with every field whose default is a value written
     * out, which is what a field is read from, so nothing here defaults one.
     * @internal
     */
    found(whole = false): Extra {
        const where = whole ? { id: this.ident, whole: true } : { id: this.ident };
        const found = this.owner.call(this.verb, where) as Extra | null;
        if (found === null) throw new Error(`clausters: the multitrack no longer holds this ${this.noun}`);
        return found;
    }

    /** Whether the multitrack still holds it. */
    get held(): boolean {
        return this.owner.call(this.verb, { id: this.ident }) !== null;
    }

    /** The multitrack it belongs to. */
    get multitrack(): Multitrack {
        return this.owner;
    }

    /** The multitrack, whose history it shares (`Editing.of`). @internal */
    get historyOwner(): object {
        return this.owner;
    }
}

/** The fields a region writes under their own names. */
const REGION_FIELDS = ["id", "position", "length", "content", "name", "layer",
    "fade_in", "fade_out", "muted", "level", "pan", "color", "automation",
    "snap", "lock", "timebase", "reverse", "matrix", "group", "link", "effects",
    "processed", "keep_pitch", "pitch", "formants", "midi_output",
];

/** The fields a track writes under their own names. */
const TRACK_FIELDS = ["id", "name", "comment", "take_lanes", "active", "automation", "muted",
    "soloed", "level", "pan", "width", "color", "channels", "config", "effects", "feed",
    "output", "sends", "children", "folder", "route_children", "solo_safe", "hidden", "instrument",
    "frozen", "timebase", "record_inputs", "midi_input", "midi_output", "record_safe", "monitor", "automation_mode"];

/** **What a region's lock holds** ({@link Region.lock}). */
export interface RegionLock {
    /** Where it is: its position, its take lane and its track. */
    position: boolean;
    /** How long it is. */
    length: boolean;
    /** Everything: a region locked so is not edited at all. */
    everything: boolean;
}

/**
 * **One placed thing on a take lane**: a span of the timeline, and what fills
 * it -- a view of a region the multitrack holds, made by `lane.regions.add`.
 *
 * `position` and `length` are the region's own, in seconds. They are **not**
 * the content's: a region may show part of what it holds, and trimming moves
 * these without touching the source. Each field is written through the
 * multitrack's own verb: the position and the layer are where it is placed,
 * the length and the content what it shows, the fades its fades, and the rest
 * a rewrite of its take lane.
 */
export class Region extends Held {
    protected get verb(): string {
        return "region";
    }

    protected get noun(): string {
        return "region";
    }

    #region(): Extra {
        return this.found().region as Extra;
    }

    /** The region whole, for reading a field. */
    #fields(): Extra {
        return this.found(true).region as Extra;
    }

    /** The take lane it sits on. */
    get takeLane(): TakeLane {
        return this.owner.viewOf(TakeLane, num(this.found().takeLane));
    }

    /** The track it belongs to. */
    get track(): Track {
        return this.owner.viewOf(Track, num(this.found().track));
    }

    /** Where it starts on the timeline, in seconds. */
    get position(): number {
        return num(this.#fields().position);
    }

    set position(value: number) {
        this.place(undefined, { position: value });
    }

    /** Which of the overlapping regions on its take lane is on top -- higher is nearer the front. */
    get layer(): number {
        return num(this.#fields().layer);
    }

    set layer(value: number) {
        this.place(undefined, { layer: value });
    }

    /**
     * **Places it**: on `takeLane` -- of this track or of another -- at
     * `position`, on `layer`, each left as it is when not given. One edit,
     * whatever moved, so it undoes in one step.
     */
    place(takeLane?: TakeLane, { position, layer }: { position?: number; layer?: number } = {}): void {
        const found = this.found(true);
        const region = found.region as Extra;
        this.owner.editIntent({
            intent: "placeregion",
            region: this.ident,
            track: takeLane === undefined ? num(found.track) : num(takeLane.found().track),
            take_lane: takeLane === undefined ? num(found.takeLane) : takeLane.ident,
            position: position ?? num(region.position),
            layer: Math.trunc(layer ?? num(region.layer)),
        }, "move a region");
    }

    /** How long it occupies, in seconds -- not the content's length. */
    get length(): number {
        return num(this.#fields().length);
    }

    set length(value: number) {
        this.trim({ length: value });
    }

    /** What fills it, as a value: change it by assigning one. */
    get content(): Content {
        return Content.read(this.#fields().content as Extra);
    }

    set content(value: Content) {
        this.trim({ content: value });
    }

    /**
     * **How much of it shows, and from where**: a right-hand trim moves the
     * length, a left-hand one the position, the length and the window into the
     * source -- which is why the content is part of it. What is not given is
     * left as it is.
     */
    trim({ position, length, content }: { position?: number; length?: number; content?: Content } = {}): void {
        const region = this.#fields();
        const intent: Extra = {
            intent: "trimregion",
            region: this.ident,
            position: position ?? num(region.position),
            length: length ?? num(region.length),
        };
        if (content !== undefined) intent.content = content.write();
        this.owner.editIntent(intent, "trim a region");
    }

    /** Its fade in, as a value, or `undefined`. */
    get fadeIn(): Fade | undefined {
        const fade = this.#fields().fade_in as Extra | undefined;
        return fade ? Fade.read(fade) : undefined;
    }

    set fadeIn(value: Fade | undefined) {
        this.#fades(value, this.fadeOut);
    }

    /** Its fade out, as a value, or `undefined`. */
    get fadeOut(): Fade | undefined {
        const fade = this.#fields().fade_out as Extra | undefined;
        return fade ? Fade.read(fade) : undefined;
    }

    set fadeOut(value: Fade | undefined) {
        this.#fades(this.fadeIn, value);
    }

    #fades(fadeIn: Fade | undefined, fadeOut: Fade | undefined): void {
        const intent: Extra = { intent: "faderegion", region: this.ident };
        if (fadeIn !== undefined) intent.fade_in = fadeIn.write();
        if (fadeOut !== undefined) intent.fade_out = fadeOut.write();
        this.owner.editIntent(intent, "fade a region");
    }

    /** Sets `port` of its strip, alone. */
    #parameter(port: string, value: number | boolean, label: string): void {
        this.owner.setParameter(`region/${this.ident}/${port}`, value, label);
    }

    /** What a reader calls it -- a label, never a second identity. */
    get name(): string | undefined {
        return this.#fields().name as string | undefined;
    }

    set name(value: string | undefined) {
        this.#write("name", value, "rename a region");
    }

    /** Silenced without being removed. The region's own, not its track's. */
    get muted(): boolean {
        return this.#fields().muted === true;
    }

    set muted(value: boolean) {
        this.#parameter("mute", Boolean(value), "mute a region");
    }

    /**
     * **Its level**, as a linear gain: before the track's fader, so the two
     * multiply. Unity by default.
     */
    get level(): number {
        const level = this.#fields().level;
        return level === undefined ? 1 : num(level);
    }

    set level(value: number) {
        this.#parameter("gain", value, "set a region's level");
    }

    /**
     * **Its effects**, in the order they process it, before its track's.
     * Setting the list is one edit, which one undo puts back.
     */
    get effects(): Effect[] {
        return readChain(this.#fields().effects);
    }

    set effects(effects: Iterable<Effect>) {
        this.owner.editIntent(
            { intent: "seteffects", owner: { region: this.ident }, effects: writeChain(effects) },
            "set a region's effects",
        );
    }

    /**
     * **The processes rendered into what it reads**, in the order they were
     * applied over the source it read before the first: an offline process
     * applied to it (`MultitrackEditor.process`), which a render sets, never
     * an edit of the list. Empty when none was.
     */
    get processes(): Effect[] {
        const processed = (this.#fields().processed as Extra | undefined) ?? {};
        return readChain(processed.processes);
    }

    /** **Its pan**, -1 (left) to 1 (right), before the track's. */
    get pan(): number {
        const pan = this.#fields().pan;
        return pan === undefined ? 0 : num(pan);
    }

    set pan(value: number) {
        this.#parameter("pan", value, "pan a region");
    }

    /** The color its box is drawn in, as a CSS color; `null` is the track's. */
    get color(): string | null {
        const color = this.#fields().color;
        return typeof color === "string" ? color : null;
    }

    set color(value: string | null) {
        this.#write("color", value, "color a region");
    }

    /**
     * **Its snap point**, in seconds from its start: the instant of it a move
     * and a quantize put on the grid, rather than its start. `0` is the
     * start.
     */
    get snap(): number {
        const snap = this.#fields().snap;
        return snap === undefined ? 0 : num(snap);
    }

    set snap(value: number) {
        this.#write("snap", Number(value) || undefined, "set the snap point");
    }

    /**
     * **What its lock holds**: `position`, `length` and `everything`, each a
     * boolean. A held position or length refuses an edit that would move
     * it; everything refuses any edit but the lock's own.
     */
    get lock(): RegionLock {
        const lock = (this.#fields().lock ?? {}) as Extra;
        return {
            position: lock.position === true,
            length: lock.length === true,
            everything: lock.everything === true,
        };
    }

    set lock(value: Partial<RegionLock>) {
        const lock: Extra = {};
        for (const key of ["position", "length", "everything"] as const) {
            if (value[key]) lock[key] = true;
        }
        const any = Object.keys(lock).length > 0;
        this.#write("lock", any ? lock : undefined, any ? "lock" : "unlock");
    }

    /**
     * **What a tempo change does to it**: `"time"` (nothing), `"beats"` (it
     * moves with its beat) or `"beats_stretched"` (it moves and stretches),
     * or `null` for fixed in time, the default.
     */
    get timebase(): string | null {
        const timebase = this.#fields().timebase;
        return typeof timebase === "string" ? timebase : null;
    }

    set timebase(value: string | null) {
        this.#write("timebase", value, "set the timebase");
    }

    /** **Whether it reads its source backwards.** Changed by the editor's `reverse`, which keeps what it shows. */
    get reverse(): boolean {
        return this.#fields().reverse === true;
    }

    /**
     * **Whether it is kept at its pitch**: its playrate changes how long it
     * lasts and not how high it sounds. Changed by the editor's `keepPitch`
     * and `stretch`.
     */
    get keepPitch(): boolean {
        return this.#fields().keep_pitch === true;
    }

    /** **Its transposition**, in semitones, over what its playrate does to its pitch. Changed by the editor's `transpose`. */
    get pitch(): number {
        return Number(this.#fields().pitch ?? 0);
    }

    /** **Whether its formants are kept** when it is transposed. Changed by the editor's `keepFormants`. */
    get formants(): boolean {
        return this.#fields().formants === true;
    }

    /**
     * **The MIDI output a box of notes plays out of**, by its name, in place
     * of its track's ({@link Track.midiOutput}); `undefined` for the track's.
     * Changed by the editor's `regionMidiOutput`.
     */
    get midiOutput(): string | undefined {
        return this.#fields().midi_output as string | undefined;
    }

    /**
     * **How its source's channels reach its outputs**, or `null` for as
     * recorded: a list of source channels per output (`-1` silent), or a list
     * of gains per output (a negative gain inverts the polarity). Changed by
     * the editor's `channels` and `polarity`.
     */
    get matrix(): number[] | number[][] | null {
        return (this.#fields().matrix ?? null) as number[] | number[][] | null;
    }

    /** The group it is acted on whole with, or `null` ({@link Multitrack.group}). */
    get group(): number | null {
        const group = this.#fields().group;
        return group === undefined || group === null ? null : num(group);
    }

    /** The copies it is linked with, or `null` ({@link Multitrack.link}). */
    get link(): number | null {
        const link = this.#fields().link;
        return link === undefined || link === null ? null : num(link);
    }

    /** Fields a newer writer wrote, carried as they are. */
    get extra(): Extra {
        return unknownFields(this.#fields(), ...REGION_FIELDS);
    }

    /**
     * **The curves that act on this placement alone**, as a live collection:
     * drawn inside the region, their points in seconds from its start.
     */
    get automation(): Curves {
        return new Curves(this.owner, ["region", this.ident]);
    }

    /** Where it ends: its position plus its length. */
    get end(): number {
        const region = this.#region();
        return num(region.position) + num(region.length);
    }

    /**
     * Whether the two occupy any of the same time. Half-open, so a region
     * ending exactly where the next begins does not overlap it -- which is what
     * makes a cut into two regions not a crossfade.
     */
    overlaps(other: Region): boolean {
        return this.position < other.end && other.position < this.end;
    }

    /** One field written by rewriting its take lane, which keeps every region's identity. */
    #write(field: string, value: unknown, label: string): void {
        const lane = num(this.found().takeLane);
        const regions = this.owner.laneRegions(lane);
        for (const region of regions) {
            if (num(region.id) !== this.ident) continue;
            if (value === undefined || value === null) delete region[field];
            else region[field] = value;
        }
        this.owner.editIntent({ intent: "settakelane", take_lane: lane, regions }, label);
    }

    /**
     * Takes it off its take lane. This object is left detached, and an undo
     * that brings the region back brings it back too.
     */
    remove(): void {
        const lane = num(this.found().takeLane);
        const regions = this.owner.laneRegions(lane).filter((r) => num(r.id) !== this.ident);
        this.owner.editIntent({ intent: "settakelane", take_lane: lane, regions }, "remove a region");
    }

    /** The region as the crate writes it. */
    write(): Extra {
        return { ...this.#region() };
    }
}

/**
 * **The regions a take lane holds, as a live collection**, in position order:
 * iterate it, index it with `item`, and `add` one.
 */
export class Regions {
    readonly #lane: TakeLane;

    /** @internal */
    constructor(lane: TakeLane) {
        this.#lane = lane;
    }

    #ids(): number[] {
        const ids = this.#lane.owner.idsOf("regions", { takeLane: this.#lane.ident });
        if (ids === null) throw new Error("clausters: the multitrack no longer holds this take lane");
        return ids;
    }

    /** How many regions it holds. */
    get length(): number {
        return this.#ids().length;
    }

    [Symbol.iterator](): IterableIterator<Region> {
        return this.#ids().map((id) => this.#lane.owner.viewOf(Region, id))[Symbol.iterator]();
    }

    /** The region at index `i` in position order (negative counts from the end). */
    item(i: number): Region {
        const id = this.#ids().at(i);
        if (id === undefined) throw new RangeError(`the take lane holds no region at index ${i}`);
        return this.#lane.owner.viewOf(Region, id);
    }

    /**
     * **Places a region** at `position` for `length` seconds, filled with
     * `content`, and answers it. The multitrack names it.
     */
    add(position: number, length: number, content: Content, {
        name, layer = 0, fadeIn, fadeOut, muted = false,
    }: { name?: string; layer?: number; fadeIn?: Fade; fadeOut?: Fade; muted?: boolean } = {}): Region {
        const owner = this.#lane.owner;
        const [id] = owner.mint(1);
        const written: Extra = { id, position, length, content: content.write() };
        if (name !== undefined) written.name = String(name);
        if (layer) written.layer = Math.trunc(layer);
        if (fadeIn !== undefined) written.fade_in = fadeIn.write();
        if (fadeOut !== undefined) written.fade_out = fadeOut.write();
        if (muted) written.muted = true;
        owner.editIntent({
            intent: "settakelane",
            take_lane: this.#lane.ident,
            regions: [...owner.laneRegions(this.#lane.ident), written],
        }, "add a region");
        return owner.viewOf(Region, id!);
    }
}

/**
 * **One of a track's several contents**: an ordered list of regions -- a view
 * of a take lane the multitrack holds, made by `track.takeLanes.add` (a track
 * starts with one).
 */
export class TakeLane extends Held {
    protected get verb(): string {
        return "takeLane";
    }

    protected get noun(): string {
        return "take lane";
    }

    #lane(): Extra {
        return this.found().takeLane as Extra;
    }

    /** The track that holds it. */
    get track(): Track {
        return this.owner.viewOf(Track, num(this.found().track));
    }

    /** What a reader calls it. */
    get name(): string | undefined {
        return (this.found(true).takeLane as Extra).name as string | undefined;
    }

    set name(value: string | undefined) {
        const track = num(this.found().track);
        this.owner.rewriteTrack(track, (t) => {
            for (const lane of (t.take_lanes as Extra[] | undefined) ?? []) {
                if (num(lane.id) !== this.ident) continue;
                if (value === undefined) delete lane.name;
                else lane.name = value;
            }
        }, "rename a take lane");
    }

    /** Its regions, as a live collection in position order. */
    get regions(): Regions {
        return new Regions(this);
    }

    /** Where its last region ends, or zero when there are none. */
    get end(): number {
        return ((this.found(true).takeLane as Extra).regions as Extra[])
            .reduce((most, r) => Math.max(most, num(r.position) + num(r.length)), 0);
    }

    /** Takes it off its track, with its regions. This object is left detached. */
    remove(): void {
        const track = num(this.found().track);
        this.owner.rewriteTrack(track, (t) => {
            t.take_lanes = ((t.take_lanes as Extra[] | undefined) ?? [])
                .filter((lane) => num(lane.id) !== this.ident);
        }, "remove a take lane");
    }

    /** The take lane as the crate writes it. */
    write(): Extra {
        return { ...this.#lane() };
    }
}

/**
 * **The take lanes a track holds, as a live collection**: iterate it, index it
 * with `item`, and `add` one.
 */
export class TakeLanes {
    readonly #track: Track;

    /** @internal */
    constructor(track: Track) {
        this.#track = track;
    }

    /** @internal */
    ids(): number[] {
        const ids = this.#track.owner.idsOf("takeLanes", { track: this.#track.ident });
        if (ids === null) throw new Error("clausters: the multitrack no longer holds this track");
        return ids;
    }

    /** How many take lanes it holds. */
    get length(): number {
        return this.ids().length;
    }

    [Symbol.iterator](): IterableIterator<TakeLane> {
        return this.ids().map((id) => this.#track.owner.viewOf(TakeLane, id))[Symbol.iterator]();
    }

    /** The take lane at index `i` (negative counts from the end). */
    item(i: number): TakeLane {
        const id = this.ids().at(i);
        if (id === undefined) throw new RangeError(`the track holds no take lane at index ${i}`);
        return this.#track.owner.viewOf(TakeLane, id);
    }

    /** **Adds an empty take lane** under the others, and answers it. */
    add(name?: string): TakeLane {
        const owner = this.#track.owner;
        const [id] = owner.mint(1);
        const written: Extra = { id };
        if (name !== undefined) written.name = String(name);
        owner.rewriteTrack(this.#track.ident, (t) => {
            t.take_lanes = [...((t.take_lanes as Extra[] | undefined) ?? []), written];
        }, "add a take lane");
        return owner.viewOf(TakeLane, id!);
    }
}

/**
 * **A row of the multitrack**: several take lanes, one of them playing, the
 * curves over it, and whatever the client says it is -- a view of a track the
 * multitrack holds, made by `mt.tracks.add`.
 *
 * **What a track *is* -- an instrument, a bus, a folder -- is not here.** That
 * is `config`, carried and never interpreted, for the reason a leaf is opaque:
 * a def is code in the language of whoever wrote it. What the document owns is
 * the structure: which take lanes, which one plays, what is placed on them.
 */
export class Track extends Held {
    protected get verb(): string {
        return "track";
    }

    /** This track's content as a lane of an {@link Area}. @internal */
    areaLane(): Extra {
        return { track: this.ident };
    }

    protected get noun(): string {
        return "track";
    }

    #set(field: string, value: unknown, label: string): void {
        this.owner.rewriteTrack(this.ident, (t) => {
            if (value === undefined || value === null) delete t[field];
            else t[field] = value;
        }, label);
    }

    /** Sets `port` of its strip, alone. */
    #parameter(port: string, value: number | boolean, label: string): void {
        this.owner.setParameter(`track/${this.ident}/${port}`, value, label);
    }

    /** What a reader calls it. */
    get name(): string | undefined {
        return this.found(true).name as string | undefined;
    }

    set name(value: string | undefined) {
        this.#set("name", value, "rename a track");
    }

    /**
     * **What is written about it**: free text, of as many lines as it takes,
     * saved with the multitrack and read by nothing that sounds. `null`, or
     * an empty text, is nothing.
     */
    get comment(): string | null {
        const comment = this.found(true).comment;
        return typeof comment === "string" ? comment : null;
    }

    set comment(value: string | null) {
        const intent: Extra = { intent: "setcomment", track: this.ident };
        if (value) intent.comment = String(value);
        this.owner.editIntent(intent, "comment on a track");
    }

    /** Silenced. */
    get muted(): boolean {
        return this.found(true).muted === true;
    }

    set muted(value: boolean) {
        this.#parameter("mute", Boolean(value), "mute a track");
    }

    /**
     * Marked as soloed. Whether a solo anywhere silences everything else is the
     * mixer's rule and not the document's.
     */
    get soloed(): boolean {
        return this.found(true).soloed === true;
    }

    set soloed(value: boolean) {
        this.#set("soloed", Boolean(value), "solo a track");
    }

    /** Where its fader is, as a linear gain. */
    get level(): number {
        return num(this.found(true).level);
    }

    set level(value: number) {
        this.#parameter("gain", value, "set a track's level");
    }

    /**
     * **The bus it is fed by**, by id, for a bus track or a return; `undefined`
     * for a track that plays its regions.
     */
    get feed(): number | undefined {
        const feed = this.found(true).feed as Extra | undefined;
        return feed && typeof feed === "object" && "bus" in feed ? num(feed.bus) : undefined;
    }

    set feed(bus: number | undefined) {
        this.#set("feed", bus === undefined ? undefined : { bus: Number(bus) }, "set a track's feed");
    }

    /**
     * **Where its output goes**: a bus, by id; `undefined`, its parent (the
     * group that sums it, or the master); `"master"`, the master past the
     * group; or `"none"`, nowhere, the track heard by its sends alone.
     */
    get output(): number | "master" | "none" | undefined {
        const output = this.found(true).output;
        if (output === "master" || output === "none") return output;
        return output === undefined || output === null ? undefined : num(output);
    }

    set output(to: number | "master" | "none" | undefined) {
        this.#set("output", to === undefined || typeof to === "string" ? to : Number(to), "set a track's output");
    }

    /** **Its sends**, each its signal at one tap carried to a bus. One edit. */
    get sends(): Send[] {
        return ((this.found(true).sends as Extra[] | undefined) ?? []).map((s) => Send.read(s));
    }

    set sends(sends: Iterable<Send>) {
        const written = writeSends(sends);
        this.#set("sends", written.length > 0 ? written : undefined, "set a track's sends");
    }

    /**
     * **The tracks it contains**, a folder's: for display, selection and
     * edits. Containment carries no signal.
     */
    get children(): Track[] {
        return ((this.found(true).children as number[] | undefined) ?? []).map((id) =>
            this.owner.viewOf(Track, num(id)),
        );
    }

    set children(tracks: Iterable<Track>) {
        const ids = [...tracks].map((t) => t.ident);
        this.#set("children", ids.length > 0 ? ids : undefined, "set a folder's tracks");
    }

    /**
     * **A folder**, whether it holds tracks yet or not: what keeps a folder
     * made empty, or emptied, one. A track that holds tracks is a folder
     * whatever this says.
     */
    get folder(): boolean {
        const found = this.found(true);
        return found.folder === true || ((found.children as number[] | undefined)?.length ?? 0) > 0;
    }

    set folder(value: boolean) {
        this.#set("folder", value ? true : undefined, "make a track a folder");
    }

    /**
     * **Whether its children go to the bus it is fed by**, those that name no
     * output of their own: a folder that sums them.
     */
    get routeChildren(): boolean {
        return this.found(true).route_children === true;
    }

    set routeChildren(value: boolean) {
        this.#set("route_children", value ? true : undefined, "route a folder's tracks");
    }

    /** **Never silenced by a solo** elsewhere. */
    get soloSafe(): boolean {
        return this.found(true).solo_safe === true;
    }

    set soloSafe(value: boolean) {
        this.#set("solo_safe", value ? true : undefined, "make a track solo safe");
    }

    /**
     * **Out of sight**: no row and no strip in a mixer, nor for what it
     * holds. It sounds as it did.
     */
    get hidden(): boolean {
        return this.found(true).hidden === true;
    }

    set hidden(value: boolean) {
        this.#set("hidden", value ? true : undefined, value ? "hide tracks" : "show tracks");
    }

    /**
     * **Where its meter reads it**: `"post_fader"` (the default),
     * `"pre_fader"` or `"pre_effects"`, the taps a send reads at. What it
     * sounds like is not changed.
     */
    get meterTap(): string {
        return (this.found(true).meter_tap as string | undefined) ?? "post_fader";
    }

    set meterTap(tap: string) {
        if (!["pre_effects", "pre_fader", "post_fader"].includes(tap)) throw new RangeError(`no tap ${tap}`);
        this.#set("meter_tap", tap === "post_fader" ? undefined : tap, "set where a track is metered");
    }

    /**
     * **Whether it plays a render of itself** in place of its regions and
     * its effects (`MultitrackEditor.freeze`), which a render sets.
     */
    get frozen(): boolean {
        return this.found(true).frozen !== undefined;
    }

    /** **The def its notes play**, each note that names none of its own. */
    /**
     * **Which axis its regions are fixed on** when the tempo map changes, each
     * that states none of its own: `"time"`, `"beats"` or `"beats_stretched"`;
     * `undefined` is time.
     */
    get timebase(): string | undefined {
        return this.found(true).timebase as string | undefined;
    }

    set timebase(value: string | undefined) {
        this.#set("timebase", value, "set a track's timebase");
    }

    /**
     * **The device's input channels it records**, in order, counted from zero:
     * as many as what it records is wide. Empty records the first ones, as many
     * as the track plays.
     */
    get recordInputs(): number[] {
        return ((this.found(true).record_inputs as number[] | undefined) ?? []).map(num);
    }

    set recordInputs(value: Iterable<number>) {
        const inputs = [...value].map((i) => Math.trunc(i));
        this.#set("record_inputs", inputs.length > 0 ? inputs : undefined, "set a track's record inputs");
    }

    /**
     * **The MIDI input it records and is heard from**, by its name
     * (`GuiHost.midiInputs`), connected or not; `undefined` for every one.
     */
    get midiInput(): string | undefined {
        return this.found(true).midi_input as string | undefined;
    }

    set midiInput(name: string | undefined) {
        this.#set("midi_input", name || undefined, "set a track's MIDI input");
    }

    /**
     * **The MIDI output its notes go out of**, by its name
     * (`GuiHost.midiOutputs`), connected or not, in place of its instrument;
     * `undefined` for the instrument. A note that names an instrument of its
     * own keeps it, and a render of the multitrack has none of what goes out.
     */
    get midiOutput(): string | undefined {
        return this.found(true).midi_output as string | undefined;
    }

    set midiOutput(name: string | undefined) {
        this.#set("midi_output", name || undefined, "set a track's MIDI output");
    }

    /** **Never recorded on**: a window refuses to arm it. */
    get recordSafe(): boolean {
        return this.found(true).record_safe === true;
    }

    set recordSafe(value: boolean) {
        this.#set("record_safe", value ? true : undefined, "make a track record safe");
    }

    /**
     * **Whether its input is heard**, through its level and pan: `"off"` (the
     * default), `"auto"`, while it is armed and does not play what it holds, or
     * `"on"`, always.
     */
    get monitor(): string {
        return (this.found(true).monitor as string | undefined) ?? "off";
    }

    set monitor(way: string) {
        if (!["off", "auto", "on"].includes(way)) throw new RangeError(`no way to monitor ${way}`);
        this.#set("monitor", way === "off" ? undefined : way, "set how a track is monitored");
    }

    /**
     * **What its curves do while the transport rolls**: `"off"` (ignored),
     * `"read"`, or a mode a hand on a control writes in -- `"touch"`,
     * `"latch"`, `"write"`, `"trim"`. `undefined` is read.
     */
    get automationMode(): string | undefined {
        return this.found(true).automation_mode as string | undefined;
    }

    set automationMode(value: string | undefined) {
        this.#set("automation_mode", value, "set a track's automation mode");
    }

    /**
     * **What plays its notes**, those that name no instrument of their own or
     * the `"default"`: a def's name, or an {@link Effect} where it holds more than that. A
     * synth's def is made for each note, the effect's `values` being the
     * controls a note does not say; a hosted plugin (an effect with its
     * `plugin`) is one node of the track's, which every note is given.
     * `undefined` is the default instrument.
     */
    get instrument(): string | Effect | undefined {
        const held = this.found(true).instrument as string | Extra | undefined;
        return typeof held === "object" && held !== null ? Effect.read(held) : held;
    }

    set instrument(value: string | Effect | undefined) {
        const written = value instanceof Effect ? { ...value.write(), id: 0 } : value;
        this.#set("instrument", written, "set a track's instrument");
    }

    /**
     * **Its effects**, in the order they process it: inserts on its strip,
     * before its fader. Setting the list is one edit, which one undo puts
     * back.
     */
    get effects(): Effect[] {
        return readChain(this.found(true).effects);
    }

    set effects(effects: Iterable<Effect>) {
        this.owner.editIntent(
            { intent: "seteffects", owner: { track: this.ident }, effects: writeChain(effects) },
            "set a track's effects",
        );
    }

    /**
     * Where its image sits, `-1` (left) to `1` (right): a pan over a mono
     * track and a balance over a stereo one. Centred unless it says otherwise.
     */
    get pan(): number {
        return num(this.found(true).pan);
    }

    set pan(value: number) {
        this.#parameter("pan", value, "set a track's pan");
    }

    /**
     * How wide its stereo image is: `1` as recorded, `0` mono, `2` as wide as
     * the strip makes it.
     */
    get width(): number {
        return num(this.found(true).width);
    }

    set width(value: number) {
        this.#parameter("width", value, "set a track's width");
    }

    /**
     * The color it is drawn in, as a CSS color: its header, and the boxes on
     * it that state none. `null` is the theme's.
     */
    get color(): string | null {
        const color = this.found(true).color;
        return typeof color === "string" ? color : null;
    }

    set color(value: string | null) {
        this.#set("color", value === null ? null : String(value), "color a track");
    }

    /** How wide it is, in channels -- two unless it says otherwise. */
    get channels(): number {
        return num(this.found(true).channels);
    }

    set channels(value: number) {
        this.#set("channels", Math.trunc(value), "set a track's width");
    }

    /** What the client says the track is, carried and never read. */
    get config(): unknown {
        return this.found(true).config;
    }

    set config(value: unknown) {
        this.#set("config", value, "configure a track");
    }

    /** Fields a newer writer wrote, carried as they are. */
    get extra(): Extra {
        return unknownFields(this.found(true), ...TRACK_FIELDS);
    }

    /** Its take lanes, as a live collection. */
    get takeLanes(): TakeLanes {
        return new TakeLanes(this);
    }

    /**
     * Which take lane plays, as an index into {@link Track.takeLanes}. Setting it
     * is comping's one verb.
     */
    get active(): number {
        return num(this.found(true).active);
    }

    set active(index: number) {
        this.activeTakeLane = this.takeLanes.item(index);
    }

    /** The take lane that plays, or `undefined` when `active` names one that is not there. */
    get activeTakeLane(): TakeLane | undefined {
        const ids = this.takeLanes.ids();
        const id = ids[this.active];
        return id === undefined ? undefined : this.owner.viewOf(TakeLane, id);
    }

    set activeTakeLane(lane: TakeLane | undefined) {
        if (lane === undefined) return;
        this.owner.editIntent(
            { intent: "setactivetakelane", track: this.ident, take_lane: lane.ident },
            "choose a take",
        );
    }

    /**
     * **The curves over the track**, as a live collection: drawn in rows beside
     * it, their points in the multitrack's seconds.
     */
    get automation(): Curves {
        return new Curves(this.owner, ["track", this.ident]);
    }

    /**
     * Where its last region ends, across **every** take lane -- what it spans
     * rather than what it plays, since an alternate take is still part of the
     * multitrack.
     */
    get end(): number {
        let end = 0;
        for (const lane of this.found(true).take_lanes as Extra[]) {
            for (const r of lane.regions as Extra[]) {
                end = Math.max(end, num(r.position) + num(r.length));
            }
        }
        return end;
    }

    /** Takes it out of the multitrack, with everything on it. This object is left detached. */
    remove(): void {
        const tracks = this.owner.tracksWritten().filter((t) => num(t.id) !== this.ident);
        this.owner.editIntent({ intent: "settracks", tracks }, "remove a track");
    }

    /** The track as the crate writes it. */
    write(): Extra {
        return { ...this.found() };
    }
}

/**
 * **The multitrack's tracks, as a live collection** in the order shown:
 * iterate it, index it with `item`, and `add` one.
 */
export class Tracks {
    readonly #owner: Multitrack;

    /** @internal */
    constructor(owner: Multitrack) {
        this.#owner = owner;
    }

    #ids(): number[] {
        return this.#owner.idsOf("tracks") ?? [];
    }

    /** How many tracks there are. */
    get length(): number {
        return this.#ids().length;
    }

    [Symbol.iterator](): IterableIterator<Track> {
        return this.#ids().map((id) => this.#owner.viewOf(Track, id))[Symbol.iterator]();
    }

    /** The track at index `i` (negative counts from the end). */
    item(i: number): Track {
        const id = this.#ids().at(i);
        if (id === undefined) throw new RangeError(`the multitrack holds no track at index ${i}`);
        return this.#owner.viewOf(Track, id);
    }

    /** **Adds a track** under the others, with one empty take lane, and answers it. */
    add(name?: string, {
        muted = false, soloed = false, level = 1, channels = 2, config,
    }: { muted?: boolean; soloed?: boolean; level?: number; channels?: number; config?: unknown } = {}): Track {
        const [trackId, laneId] = this.#owner.mint(2);
        const written: Extra = { id: trackId, take_lanes: [{ id: laneId }] };
        if (name !== undefined) written.name = String(name);
        if (muted) written.muted = true;
        if (soloed) written.soloed = true;
        if (level !== 1) written.level = Number(level);
        if (channels !== 2) written.channels = Math.trunc(channels);
        if (config !== undefined) written.config = config;
        this.#owner.editIntent(
            { intent: "settracks", tracks: [...this.#owner.tracksWritten(), written] },
            "add a track",
        );
        return this.#owner.viewOf(Track, trackId!);
    }
}

/**
 * **A named point on the timeline**, at a second -- a view of a marker the
 * multitrack holds, made by `mt.markers.add`.
 */
export class Marker extends Held {
    protected get verb(): string {
        return "marker";
    }

    protected get noun(): string {
        return "marker";
    }

    /** Where it is, in seconds. */
    get at(): number {
        return num(this.found().at);
    }

    set at(value: number) {
        this.#set(value, this.name, this.color);
    }

    /** What it is called. */
    get name(): string | undefined {
        return this.found(true).name as string | undefined;
    }

    set name(value: string | undefined) {
        this.#set(this.at, value, this.color);
    }

    /**
     * Its colour, as `"#rrggbb"`; `undefined` for the one its place on the
     * ruler gives it.
     */
    get color(): string | undefined {
        return this.found(true).color as string | undefined;
    }

    set color(value: string | undefined) {
        this.#set(this.at, this.name, value);
    }

    #set(at: number, name: string | undefined, color: string | undefined): void {
        const intent: Extra = { intent: "setmarker", marker: this.ident, at };
        if (name !== undefined) intent.name = String(name);
        if (color !== undefined) intent.color = String(color);
        this.owner.editIntent(intent, "set a marker");
    }

    /** Takes it off the timeline. This object is left detached. */
    remove(): void {
        this.found();
        this.owner.editIntent({ intent: "removemarker", marker: this.ident }, "remove a marker");
    }

    /** The marker as the crate writes it. */
    write(): Extra {
        return { ...this.found() };
    }
}

/**
 * **The multitrack's markers, as a live collection** in position order:
 * iterate it, index it with `item`, and `add` one. Several may share an
 * instant: unlike a tempo, two names for one moment is a thing people do.
 */
export class Markers {
    readonly #owner: Multitrack;

    /** @internal */
    constructor(owner: Multitrack) {
        this.#owner = owner;
    }

    #ids(): number[] {
        return this.#owner.idsOf("markers") ?? [];
    }

    /** How many markers there are. */
    get length(): number {
        return this.#ids().length;
    }

    [Symbol.iterator](): IterableIterator<Marker> {
        return this.#ids().map((id) => this.#owner.viewOf(Marker, id))[Symbol.iterator]();
    }

    /** The marker at index `i` in position order (negative counts from the end). */
    item(i: number): Marker {
        const id = this.#ids().at(i);
        if (id === undefined) throw new RangeError(`the multitrack holds no marker at index ${i}`);
        return this.#owner.viewOf(Marker, id);
    }

    /**
     * **Places a marker** at `at` seconds, named `name` and coloured `color`
     * (`"#rrggbb"`) when given, and answers it.
     */
    add(at: number, name?: string, color?: string): Marker {
        const [id] = this.#owner.mint(1);
        const intent: Extra = { intent: "setmarker", marker: id, at };
        if (name !== undefined) intent.name = String(name);
        if (color !== undefined) intent.color = String(color);
        this.#owner.editIntent(intent, "add a marker");
        return this.#owner.viewOf(Marker, id!);
    }
}

/** Which holds a multitrack's curve: a track or a region, by id. */
type CurveScope = ["track" | "region", number];

/**
 * **Curves a track or a region holds, as a live collection** of
 * {@link Automation} views: iterate it, index it with `item`, and `add` one.
 */
export class Curves {
    readonly #owner: Multitrack;
    readonly #scope: CurveScope;

    /** @internal */
    constructor(owner: Multitrack, scope: CurveScope) {
        this.#owner = owner;
        this.#scope = scope;
    }

    #ids(): number[] {
        const [kind, id] = this.#scope;
        const ids = this.#owner.idsOf("automation", { [kind]: id });
        if (ids === null) throw new Error(`clausters: the multitrack no longer holds this ${kind}`);
        return ids;
    }

    /** How many curves there are. */
    get length(): number {
        return this.#ids().length;
    }

    [Symbol.iterator](): IterableIterator<Automation> {
        return this.#ids().map((id) => this.#owner.curveView(this.#scope, id))[Symbol.iterator]();
    }

    /** The curve at index `i` (negative counts from the end). */
    item(i: number): Automation {
        const id = this.#ids().at(i);
        if (id === undefined) throw new RangeError(`there is no curve at index ${i}`);
        return this.#owner.curveView(this.#scope, id);
    }

    /**
     * **The curve over `port`** of its holder's strip (`"pan"`), or `null`
     * when it has none: a curve is named by its owner and port.
     */
    find(port: string): Automation | null {
        for (const curve of this) {
            const target = curve.target;
            if (target === null || typeof target !== "object") continue;
            const { port: named, owner } = target as Extra;
            if (named === port && !owner) return curve;
        }
        return null;
    }

    /**
     * **Adds a curve** and answers it, held: `target` says what it moves, in
     * the client's terms (`{ port: "gain" }`), `points` are `[second, value]`
     * pairs or the document's points, `name` labels it. Or `target` is a free
     * {@link Automation}, which is added as it is and becomes the view.
     *
     * **A port's name alone** (`"pan"`) is a curve over that port of the
     * holder's strip: with `points` it is those, and with none it is the curve
     * a hand's menu makes, shown and with no points yet: it drives nothing,
     * its lane draws the value the port stands at as a resting line, and the
     * first point put on it starts the automation -- or, where the holder has
     * one over that port already, that one, shown.
     */
    add(target: unknown, {
        points, name, visible = false, enabled = true,
    }: { points?: Iterable<PointLike>; name?: string; visible?: boolean; enabled?: boolean } = {}): Automation {
        const given = points === undefined ? [] : [...points];
        if (typeof target === "string" && given.length === 0) {
            const [, id] = this.#scope;
            const asked = this.#owner.call("curve", { owner: id, port: target }) as { intent: Extra | null };
            if (asked.intent !== null) this.#owner.editIntent(asked.intent, "add a curve");
            const found = this.find(target);
            if (found === null) throw new Error(`clausters: the strip has no port ${JSON.stringify(target)}`);
            return found;
        }
        if (typeof target === "string") target = { port: target };
        let curve: Automation | null = null;
        let written: Extra;
        if (target instanceof Automation) {
            curve = target;
            if (curve.holder !== null) {
                throw new Error("clausters: this curve is held already: add a copy of it "
                    + "(Automation.read(curve.write()))");
            }
            written = curve.write();
        } else {
            written = { target, points: documentPoints(given) };
            if (name !== undefined) written.name = String(name);
            if (visible) written.visible = true;
            if (!enabled) written.enabled = false;
        }
        const [id] = this.#owner.mint(1);
        written.id = id;
        this.#owner.withCurves(this.#scope, (curves) => [...curves, written], "add a curve");
        if (curve === null) return this.#owner.curveView(this.#scope, id!);
        this.#owner.adoptCurve(curve, this.#scope, id!);
        return curve;
    }
}

const RIPPLES = ["off", "track", "all"];
const OVERLAPS = ["layer", "replace", "crossfade"];
const MODES = ["merge", "overwrite", "insert"];

/** The policies a verb of the multitrack is told, as its door reads them. */
function policiesOf(ripple = "off", follows = false, overlap?: string, mode = "merge"): Extra {
    const check = (what: string, value: string, among: string[]) => {
        if (!among.includes(value)) {
            throw new Error(`clausters: ${what} is one of ${among.join(", ")}, not ${JSON.stringify(value)}`);
        }
    };
    check("ripple", ripple, RIPPLES);
    if (overlap !== undefined) check("overlap", overlap, OVERLAPS);
    check("mode", mode, MODES);
    const out: Extra = { ripple, follows: Boolean(follows), paste: mode };
    if (overlap !== undefined) out.overlap = overlap;
    return out;
}

/**
 * **An area of a multitrack**: spans of time on its lanes (a track's content,
 * the take lane that plays, or one of its curves), which the multitrack's area
 * verbs act on ({@link Multitrack.delete}, {@link Multitrack.insert},
 * {@link Multitrack.crop}, {@link Multitrack.copy}).
 *
 * `new Area(start, end)` is a **time range** over every lane of every track, its
 * curves included, and `{ tracks }` names the tracks it covers;
 * {@link Area.of} is the area some regions make, each its span on its track's
 * content; {@link Area.lanes} names the lanes one by one. Times are seconds.
 */
export class Area {
    /** The area as the multitrack's door names it. @internal */
    named: Extra;

    constructor(start: number, end: number, options: { tracks?: Track[] } = {}) {
        this.named = { span: [Number(start), Number(end)], tracks: (options.tracks ?? []).map((t) => t.ident) };
    }

    /** The area `regions` make: each one's span on its track's content. */
    static of(regions: Iterable<Region>): Area {
        const area = new Area(0, 0);
        area.named = { regions: [...regions].map((r) => r.ident) };
        return area;
    }

    /** `[start, end]` on each of `lanes`: a {@link Track} for its content, a track's {@link Automation} for that curve alone. */
    static lanes(start: number, end: number, lanes: Iterable<Track | Automation>): Area {
        const area = new Area(0, 0);
        area.named = {
            rects: [...lanes].map((lane) => ({ ...lane.areaLane(), start: Number(start), end: Number(end) })),
        };
        return area;
    }
}

/**
 * **The tracks, and the timeline they are placed on** -- a handle over the
 * multitrack the shared crate holds, which a multitrack editor opened on it
 * edits in place.
 *
 * What is here rather than on a track is what the **multitrack** has one of:
 * the tempo map, the meter map, the markers, the loop. A track has none of them
 * and never disagrees with another track about them, which is the whole
 * argument for where they live.
 *
 * **What a page reads and writes is objects**: {@link Multitrack.tracks}, a
 * track's {@link Track.takeLanes}, a take lane's {@link TakeLane.regions}, the
 * curves of a track or a region and the {@link Multitrack.markers} are live
 * collections whose `add` answers the object it made, and every object is a
 * view of what the multitrack holds -- so a change is made through the object
 * it changes (`region.position = 2.0`, `track.muted = true`,
 * `region.remove()`), and no call takes or answers an id. A tempo entry, a
 * meter entry, a span, a fade and a region's content have no identity of their
 * own: they are read as values and written whole through what holds them.
 */
export class Multitrack implements CurveHolder {
    #mt: JsMultitrack;
    /**
     * The multitrack editor whose window has this multitrack open, which a
     * change made through its objects is forwarded to. @internal
     */
    window: WindowOver | null = null;

    /** What {@link Multitrack.read} hands the constructor, for the one call it makes. */
    static #reading: Extra | null = null;

    /** @param options `channels`: how wide the multitrack is -- the master's own width. */
    constructor({ channels = 2 }: { channels?: number } = {}) {
        requireCore("a Multitrack");
        const reading = Multitrack.#reading;
        Multitrack.#reading = null;
        const written = reading ?? (channels === 2 ? null : { channels: Math.trunc(channels) });
        this.#mt = new JsMultitrack(written === null ? "" : JSON.stringify(written));
    }

    /** A multitrack from the crate's JSON -- what `write` and a multitrack's file hold. */
    static read(written: Extra): Multitrack {
        Multitrack.#reading = { ...(written ?? {}) };
        return new Multitrack();
    }

    /** The multitrack as the crate's JSON. Nothing said is nothing written. */
    write(): Extra {
        return this.call("state") as Extra;
    }

    /**
     * The multitrack whole, for reading a field: every field whose default is
     * a value written out.
     */
    #whole(): Extra {
        return this.call("state", { whole: true }) as Extra;
    }

    /** **The master**: what every track sums into, and its effects. */
    get master(): Master {
        return new Master(this);
    }

    /**
     * **The session's buses**: what outputs and sends write and a bus
     * track reads. Setting the list is one edit.
     */
    get buses(): Bus[] {
        return ((this.write().buses as Extra[] | undefined) ?? []).map((b) => Bus.read(b));
    }

    set buses(buses: Iterable<Bus>) {
        this.editIntent({ intent: "setbuses", buses: [...buses].map((b) => b.write()) }, "set the buses");
    }

    /**
     * **The link sets**: edit links, mix links and VCAs. Setting the list is
     * one edit.
     */
    /**
     * **The sections**: named spans of the timeline, in position order. Setting
     * the list is one edit, which keeps the chain.
     */
    get sections(): Section[] {
        return ((this.write().sections as Extra[] | undefined) ?? []).map((s) => Section.read(s));
    }

    set sections(sections: Iterable<Section>) {
        this.editIntent(
            { intent: "setsections", sections: [...sections].map((s) => s.write()), chain: this.chain },
            "set the sections",
        );
    }

    /**
     * **The chain**: section ids, in the order they play, a section as many
     * times as it is listed (`MultitrackEditor.flattenChain` makes it the
     * timeline). Setting it is one edit.
     */
    get chain(): number[] {
        return ((this.write().chain as number[] | undefined) ?? []).map(num);
    }

    set chain(chain: Iterable<Section | number>) {
        this.editIntent(
            {
                intent: "setsections",
                sections: this.sections.map((s) => s.write()),
                chain: [...chain].map((c) => (typeof c === "number" ? c : c.id)),
            },
            "set the chain",
        );
    }

    /**
     * **A new section** from `start` to `end` seconds, named `name`. One edit.
     * Answers it, with the id it took.
     */
    addSection(start: number, end: number, name?: string): Section {
        const [id] = this.mint(1);
        const section = new Section(id, start, end, name);
        this.sections = [...this.sections, section];
        return section;
    }

    /**
     * **The mix snapshots**, in the order they were taken. Setting the list is
     * one edit; taking and recalling one are the editor's
     * (`MultitrackEditor.takeSnapshot`, `recallSnapshot`).
     */
    get snapshots(): Snapshot[] {
        return ((this.write().snapshots as Extra[] | undefined) ?? []).map((s) => Snapshot.read(s));
    }

    set snapshots(snapshots: Iterable<Snapshot>) {
        this.editIntent(
            { intent: "setsnapshots", snapshots: [...snapshots].map((s) => s.write()) },
            "set the snapshots",
        );
    }

    get links(): LinkSet[] {
        return ((this.write().links as Extra[] | undefined) ?? []).map((s) => LinkSet.read(s));
    }

    set links(links: Iterable<LinkSet>) {
        this.editIntent({ intent: "setlinks", links: [...links].map((s) => s.write()) }, "set the link sets");
    }

    /**
     * **A new link set over** `tracks`, at the end of the multitrack's: an edit
     * link and a mix link sharing every attribute by default, or a VCA's set
     * with `vca` (the VCA's track). One edit. Answers it, with the id it took.
     */
    addLink(
        tracks: Iterable<Track>,
        options: {
            edit?: boolean;
            mix?: string[];
            relative?: boolean;
            vca?: Track;
            name?: string;
            height?: boolean;
            lanes?: boolean;
        } = {},
    ): LinkSet {
        const [id] = this.mint(1);
        const link = new LinkSet(
            id,
            [...tracks].map((t) => t.ident),
            {
                edit: options.edit ?? true,
                mix: options.mix ?? ["gain", "pan", "mute", "solo", "sends", "inserts"],
                relative: options.relative ?? true,
                vca: options.vca?.ident,
                name: options.name,
                height: options.height ?? true,
                lanes: options.lanes ?? true,
            },
        );
        this.links = [...this.links, link];
        return link;
    }

    /**
     * **A new bus**, `channels` wide, at the end of the session's: one edit.
     * Answers it, with the id it took.
     */
    addBus(channels = 2, name?: string): Bus {
        const [id] = this.mint(1);
        const bus = new Bus(id, channels, name);
        this.buses = [...this.buses, bus];
        return bus;
    }

    // ---- the door, and the identity map ----

    /** The handle a multitrack editor opens over. @internal */
    get handle(): JsMultitrack {
        return this.#mt;
    }

    /**
     * **Holds `written` from now on**, the document's JSON: what the window
     * that had it open says it is now. The objects a page holds stay the
     * same objects.
     *
     * @internal
     */
    holdWritten(written: Extra): void {
        this.#mt = new JsMultitrack(JSON.stringify(written ?? {}));
    }

    /** One verb of the multitrack's door; throws with the crate's error. @internal */
    call(verb: string, args: Extra = {}): unknown {
        const answer = JSON.parse(this.#mt.call(JSON.stringify({ verb, ...args }))) as unknown;
        if (answer !== null && typeof answer === "object" && "error" in (answer as Extra)) {
            throw new Error(`clausters: ${String((answer as Extra).error)}`);
        }
        return answer;
    }

    /** `kind:id` to the one object that stands for that structure, while anything holds it. */
    readonly #objects = new Map<string, WeakRef<object>>();

    #object<T extends object>(key: string, make: () => T): T {
        const found = this.#objects.get(key)?.deref();
        if (found !== undefined) return found as T;
        const made = make();
        this.#objects.set(key, new WeakRef(made));
        return made;
    }

    /** The object of the structure `id` is, of class `cls` -- the same one every time. @internal */
    viewOf<T extends Held>(cls: new (owner: Multitrack, id: number) => T, id: number): T {
        return this.#object(`${cls.name}:${id}`, () => new cls(this, id));
    }

    /** The object of curve `id`, held by `scope` -- the same one every time. @internal */
    curveView(scope: CurveScope, id: number): Automation {
        return this.#object(`curve:${id}`, () => Automation.heldBy(this, scope, id));
    }

    /** Makes a free curve the view of curve `id`, in the identity map. @internal */
    adoptCurve(curve: Automation, scope: CurveScope, id: number): void {
        curve.bind(this, scope, id);
        this.#objects.set(`curve:${id}`, new WeakRef(curve));
    }

    /** The ids a container holds, in the order shown, or `null` when it is not there. @internal */
    idsOf(of: string, where: Extra = {}): number[] | null {
        const ids = (this.call("ids", { of, ...where }) as { ids: number[] | null }).ids;
        return ids === null ? null : ids.map(Number);
    }

    /** `count` ids nothing in the multitrack names. @internal */
    mint(count: number): number[] {
        return ((this.call("mint", { count }) as { ids: number[] }).ids).map(Number);
    }

    /**
     * Applies one edit in the multitrack's vocabulary and answers `{applied,
     * current?, reason?}`. The door the objects write through.
     *
     * @internal
     */
    applyIntent(intent: Extra, inverse = true): { applied: boolean; current?: unknown; reason?: string; version: number } {
        return this.call("apply", { intent, inverse }) as ReturnType<Multitrack["applyIntent"]>;
    }

    /**
     * **One change a page makes through an object**: applied, and answered as
     * {@link Multitrack.applyIntent} answers; throws with the multitrack's
     * reason when it refuses. `label` is what an undo would call it.
     *
     * A multitrack the multitrack application has open is the window's: the
     * change is made here and forwarded to the window, an edit of its
     * history, in the order the page made them. One with a history of this
     * page's -- one it asked for {@link Multitrack.history} -- takes the
     * change as a turn of it: recorded, and every view over it redrawn. One
     * with none just changes.
     *
     * @internal
     */
    editIntent(intent: Extra, label: string): { applied: boolean; reason?: string } {
        const context = contexts.get(this);
        const window = this.window !== null && !this.window.closed ? this.window : null;
        // the window's is the multitrack: the change is an edit of the window's
        if (window !== null) {
            const taken = this.applyIntent(intent);
            if (taken.applied) window.forward(intent, label, taken);
            else if (taken.reason) throw new Error(`clausters: ${taken.reason}`);
            return taken;
        }
        const answer = context === undefined
            ? this.applyIntent(intent, false)
            : context.scriptEdit(this, intent, label);
        if (!answer.applied && answer.reason) throw new Error(`clausters: ${answer.reason}`);
        return answer;
    }

    /**
     * One parameter set to `value`, by its name in the document
     * (`"track/10/gain"`, `"region/7/pan"`, `"master/gain"`): what each holds
     * and nothing else of its owner, as a hand on its control sets it.
     *
     * @internal
     */
    setParameter(name: string, value: number | boolean, label: string): void {
        this.editIntent({ intent: "setparameters", values: { [name]: Number(value) } }, label);
    }

    /** The tracks as written. @internal */
    tracksWritten(): Extra[] {
        return [...((this.write().tracks as Extra[] | undefined) ?? [])];
    }

    /** The regions of take lane `lane`, as written. @internal */
    laneRegions(lane: number): Extra[] {
        const found = this.call("takeLane", { id: lane }) as { takeLane: Extra } | null;
        if (found === null) throw new Error("clausters: the multitrack no longer holds this take lane");
        return [...((found.takeLane.regions as Extra[] | undefined) ?? [])];
    }

    /**
     * Rewrites one track with `change` -- a function over its written form -- as
     * the tracks stated whole, which keeps every identity.
     *
     * @internal
     */
    rewriteTrack(id: number, change: (track: Extra) => void, label: string): void {
        const tracks = this.tracksWritten();
        for (const track of tracks) if (num(track.id) === id) change(track);
        this.editIntent({ intent: "settracks", tracks }, label);
    }

    // ---- what a history asks of it ----

    /** The key and the domain it joins a history under -- a multitrack editor's. @internal */
    scriptKey(): [string, string] {
        return [keyOf("multitrack", this), "multitrack"];
    }

    // ---- the area's verbs ----

    /**
     * **Deletes what is in `area`**, one entry of the history. A region across
     * an edge is cut there, its piece outside keeping its id and reading on from
     * where it was cut; a curve keeps every value outside the area. `ripple`
     * says what closes up: `"off"` leaves the gap, `"track"` closes each lane's
     * own (and, with `follows`, the curves of a track whose content is in the
     * area with it), `"all"` closes the area's whole span on every lane of every
     * track and moves the markers after it.
     */
    delete(area: Area, options: { ripple?: "off" | "track" | "all"; follows?: boolean } = {}): void {
        this.#areaVerb("delete", area, policiesOf(options.ripple, options.follows), "delete the area");
    }

    /**
     * **Inserts time over `area`**: on each of its lanes, as much time as it is
     * long opens at its start, a region across that instant cut there and what
     * is after it moved on; with `follows` the curves of a track whose content
     * is in it open too, and with `ripple: "all"` every lane and the markers.
     */
    insert(area: Area, options: { ripple?: "off" | "track" | "all"; follows?: boolean } = {}): void {
        this.#areaVerb("insert", area, policiesOf(options.ripple, options.follows), "insert time");
    }

    /** **Crops to `area`**: on each of its lanes what is outside goes, a region across an edge cut there; nothing moves. */
    crop(area: Area): void {
        this.#areaVerb("crop", area, policiesOf(), "crop");
    }

    /**
     * **A copy of `what`**, as a clipboard holds it: an {@link Area} (its
     * regions cut at its edges and its curves' spans, each named by its port)
     * or regions, each whole, with (`follows`) the spans of their tracks' curves
     * under them. What {@link Multitrack.paste} takes.
     */
    copy(what: Area | Iterable<Region>, options: { follows?: boolean } = {}): Extra {
        const named = what instanceof Area ? what.named : { regions: [...what].map((r) => r.ident) };
        const answer = this.call("copy", { area: named, follows: Boolean(options.follows) }) as Extra;
        return answer.copied as Extra;
    }

    /**
     * **Pastes `copied`** ({@link Multitrack.copy}'s) with its start at `at`
     * seconds and its topmost row on `track` (the one it came from, with none),
     * one entry of the history. Each region is pasted whole with a new id, and
     * each curve row is written over its span on the curve of the same port of
     * its track. `mode` says what happens to what is under it: `"merge"` goes
     * over it, `"overwrite"` clears the span first, `"insert"` opens time for it
     * (on every lane, with `ripple: "all"`); `overlap` says what a region placed
     * over another does to it (`"layer"`, `"replace"`, `"crossfade"`; the
     * multitrack's own default, `crossfade`, with none). Answers the curve rows
     * that found no curve of their port where they landed, in words: a row is
     * never written onto another port.
     */
    paste(
        copied: Extra,
        at: number,
        options: {
            track?: Track;
            mode?: "merge" | "overwrite" | "insert";
            ripple?: "off" | "track" | "all";
            overlap?: "layer" | "replace" | "crossfade";
        } = {},
    ): string[] {
        let onto: number | null = null;
        if (options.track !== undefined) {
            onto = [...this.tracks].map((t) => t.ident).indexOf(options.track.ident);
        }
        const policies = policiesOf(options.ripple, false, options.overlap, options.mode);
        const answer = this.call("paste", { copied, at: Number(at), onto, policies }) as Extra;
        this.#edits(answer.intents as Extra[], "paste");
        return [...((answer.dropped as string[] | undefined) ?? [])];
    }

    // ---- what regions are to each other ----

    #relate(op: string, regions: Iterable<Region>, label: string): void {
        const ids = [...regions].map((r) => r.ident);
        const answer = this.call("relate", { op, regions: ids }) as Extra;
        if (typeof answer.error === "string") throw new Error(`clausters: ${answer.error}`);
        this.#edits(answer.intents as Extra[], label);
    }

    /**
     * **Make `regions` one group**, acted on whole: a move, a copy, a delete
     * or a selection of one member is of all of them. A member of another
     * group leaves it. One edit.
     */
    group(regions: Iterable<Region>): void {
        this.#relate("group", regions, "group");
    }

    /** **Undo the groups `regions` belong to**: their members are regions of their own again. One edit. */
    ungroup(regions: Iterable<Region>): void {
        this.#relate("ungroup", regions, "ungroup");
    }

    /**
     * **Link `regions` as copies of one another**: an edit to the content of
     * one (reversed, its channels, its polarity, slipped, its source
     * replaced) reaches the others. Copies are independent until linked. One
     * edit.
     */
    link(regions: Iterable<Region>): void {
        this.#relate("link", regions, "link the copies");
    }

    /** **Make `regions` independent of the copies they were linked to.** One edit. */
    unique(regions: Iterable<Region>): void {
        this.#relate("unique", regions, "make unique");
    }

    #areaVerb(op: string, area: Area, policies: Extra, label: string): void {
        const answer = this.call("area", { op, area: area.named, policies }) as Extra;
        this.#edits(answer.intents as Extra[], label);
    }

    /** **Several changes a verb makes, as one**: one entry of the history the multitrack has, or of its window's. */
    #edits(intents: Extra[], label: string): void {
        if (intents.length === 0) return;
        const run = () => {
            for (const intent of intents) this.editIntent(intent, label);
        };
        const window = this.window !== null && !this.window.closed ? this.window : null;
        const context = contexts.get(this);
        if (window !== null) window.history.entry(label, run);
        else if (context !== undefined) context.block(this, label, run);
        else run();
    }

    /**
     * **The multitrack's history**: the undo order its editors share, made on
     * first ask. From then on every change made through the multitrack's
     * objects is an entry of it, and a turn the windows over it see;
     * `mt.history.entry("tidy", () => ...)` makes everything inside it one
     * entry. While the multitrack application has it open it is the window's
     * history ({@link WindowHistory}), which its Ctrl+Z walks.
     */
    get history(): UndoHistory | WindowHistory {
        if (this.window !== null && !this.window.closed) return this.window.history;
        return new UndoHistory(this);
    }

    // ---- the curve holder ----

    /** Curve `id` as written, while `scope` holds it. @internal */
    writtenCurve(scope: CurveScope, id: number): Extra | null {
        const found = this.call("automation", { id }) as Extra | null;
        if (found === null || num(found[scope[0]]) !== scope[1] || found[scope[0]] === undefined) return null;
        return found.automation as Extra;
    }

    /**
     * Rewrites the curves `scope` holds with `change`, through the edit that
     * states their holder: the tracks for a track's, the take lane for a
     * region's.
     *
     * @internal
     */
    withCurves(scope: CurveScope, change: (curves: Extra[]) => Extra[], label: string): void {
        const [kind, id] = scope;
        if (kind === "track") {
            this.rewriteTrack(id, (t) => {
                t.automation = change([...((t.automation as Extra[] | undefined) ?? [])]);
            }, label);
            return;
        }
        const found = this.call("region", { id }) as Extra | null;
        if (found === null) throw new Error("clausters: the multitrack no longer holds this region");
        const lane = num(found.takeLane);
        const regions = this.laneRegions(lane);
        for (const region of regions) {
            if (num(region.id) === id) {
                region.automation = change([...((region.automation as Extra[] | undefined) ?? [])]);
            }
        }
        this.editIntent({ intent: "settakelane", take_lane: lane, regions }, label);
    }

    /**
     * Writes a curve whole and answers its id. Its points alone are the
     * multitrack's own curve verb, the one a curve drawn in a row is, and
     * whether it is shown alone is the one a menu's check is.
     *
     * @internal
     */
    writeCurve(scope: CurveScope, written: Extra, label: string): number {
        const id = num(written.id);
        const current = this.writtenCurve(scope, id);
        const without = (curve: Extra, key: string) => JSON.stringify(unknownFields(curve, key));
        if (current !== null && without(current, "visible") === without(written, "visible")) {
            this.editIntent({ intent: "showautomation", automation: id,
                              visible: Boolean(written.visible) }, label);
            return id;
        }
        if (current !== null && without(current, "points") === without(written, "points")) {
            this.editIntent({ intent: "setautomation", automation: id,
                              points: [...((written.points as Extra[] | undefined) ?? [])] }, label);
            return id;
        }
        this.withCurves(scope, (curves) => curves.map((c) => (num(c.id) === id ? written : c)), label);
        return id;
    }

    /** Removes curve `id` from `scope`. @internal */
    removeCurve(scope: CurveScope, id: number): void {
        this.withCurves(scope, (curves) => curves.filter((c) => num(c.id) !== id), "remove a curve");
    }

    // ---- reading ----

    /** What this multitrack is *at*, and the whole of what a stale edit is stale against. */
    get version(): number {
        return num(this.#whole().version);
    }

    /**
     * How wide the multitrack is, in channels -- the master's own width, and
     * what a track's output is mixed into. Set like any edit, one to eight:
     * a render writes that many, and a playback is made again over it.
     */
    get channels(): number {
        return num(this.#whole().channels);
    }

    set channels(value: number) {
        this.editIntent({ intent: "setchannels", channels: Math.trunc(value) }, "set the master's width");
    }

    /** Fields a newer writer wrote, carried as they are. */
    get extra(): Extra {
        return unknownFields(this.write(), "version", "tracks", "channels", "tempo", "meter",
                    "markers", "loop_span", "punch", "master", "buses", "links");
    }

    /** The tracks, as a live collection in the order shown. */
    get tracks(): Tracks {
        return new Tracks(this);
    }

    /** The named points, as a live collection in position order. */
    get markers(): Markers {
        return new Markers(this);
    }

    /**
     * Where the last region ends, across every track and every take lane -- how
     * long the multitrack is.
     */
    get end(): number {
        let end = 0;
        for (const track of this.tracksWritten()) {
            for (const lane of (track.take_lanes as Extra[] | undefined) ?? []) {
                for (const r of (lane.regions as Extra[] | undefined) ?? []) {
                    end = Math.max(end, num(r.position) + num(r.length));
                }
            }
        }
        return end;
    }

    /**
     * Every region, in track then take lane then position order -- **every**
     * take lane, not only the ones that play, because an alternate take still
     * names the source it plays.
     */
    *regions(): Generator<Region> {
        for (const track of this.tracksWritten()) {
            for (const lane of (track.take_lanes as Extra[] | undefined) ?? []) {
                for (const region of (lane.regions as Extra[] | undefined) ?? []) {
                    yield this.viewOf(Region, num(region.id));
                }
            }
        }
    }

    // ---- the timeline's own: the two maps and the two spans ----

    /** The tempo map's entries, in position order, as values. Change it with {@link Multitrack.setTempo}. */
    get tempo(): Tempo[] {
        return (this.#whole().tempo as Extra[]).map(Tempo.read);
    }

    /** The meter map's entries, in position order, as values. Change it with {@link Multitrack.setMeter}. */
    get meter(): Meter[] {
        return (this.#whole().meter as Extra[]).map(Meter.read);
    }

    /**
     * The tempo map this multitrack holds, as a `TempoMap`: where its beats and
     * bars fall over its seconds, with the reader's default of one beat a second
     * where it states no tempo.
     *
     * It places nothing -- every position here is already seconds -- and is what
     * a ruler draws from and what a script asks to put something on a bar. Built
     * afresh on each call, so an edited tempo is the one read.
     */
    tempoMap(): TempoMap {
        const fallback = editingDefaultTempo();
        return (
            TempoMap.fromChanges(
                this.tempo.map((t) => ({ beats: t.at, tempo: t.tempo, ramp: t.ramp })),
                fallback,
            ) ?? new TempoMap(fallback)
        );
    }

    /**
     * The tempo entry in force at beat `at`, or `undefined` when the map says
     * nothing.
     *
     * The **entry**, not a converted position; {@link Multitrack.tempoMap} is the
     * map.
     */
    tempoAt(at: number): Tempo | undefined {
        return [...this.tempo].reverse().find((t) => t.at <= at);
    }

    /** The meter entry in force at `at`, or `undefined`. */
    meterAt(at: number): Meter | undefined {
        return [...this.meter].reverse().find((m) => m.at <= at);
    }

    /**
     * Adds a tempo entry, in position order, replacing any already at that beat
     * -- two tempos at one position is a state the map should not hold.
     * The regions fixed on beats move with it, and those it brings one over
     * another are crossfaded.
     */
    setTempo(tempo: Tempo): void {
        const entries = [...this.tempo.filter((t) => t.at !== tempo.at), tempo]
            .sort((a, b) => a.at - b.at);
        // the regions fixed on beats move with it, in the same edit
        const answer = this.call("retempo", { tempo: entries.map((t) => t.write()) }) as Extra;
        this.#edits(answer.intents as Extra[], "set the tempo");
    }

    /** Adds a meter entry, on the same rule. */
    setMeter(meter: Meter): void {
        const entries = [...this.meter.filter((m) => m.at !== meter.at), meter]
            .sort((a, b) => a.at - b.at);
        this.editIntent({ intent: "setmetermap", meter: entries.map((m) => m.write()) }, "set the meter");
    }

    /**
     * **Whether an edit by hand that makes two regions overlap crossfades
     * them**: on, the edit writes the crossfade into the earlier one's fade out
     * and the later one's fade in; off, it writes none and the overlap is the
     * two summed. It acts on the edits that follow: turning it off or on
     * changes no region. A default of the multitrack, on unless turned off,
     * and set like any edit -- recorded, and drawn by every window over it.
     */
    get crossfade(): boolean {
        return (this.#whole().defaults as Extra).crossfade === true;
    }

    set crossfade(on: boolean) {
        const defaults: Extra = { ...(this.#whole().defaults as Extra), crossfade: on };
        this.editIntent({ intent: "setdefaults", defaults }, "crossfade overlaps");
    }

    /**
     * **How a region whose pitch is not its speed is read while the
     * multitrack plays**: `"vocoder"`, the phase vocoder's real-time variant,
     * or `"wsola"`, WSOLA, a simpler algorithm at about half the cost and well
     * below in quality. A render that reads as heard reads with it too; one
     * read offline reads with the phase vocoder's offline variant whatever
     * this says. The vocoder unless set; set like any edit -- recorded, and
     * heard by every window over it (the Region menu's Stretch while
     * playing).
     */
    get realTimeStretch(): "vocoder" | "wsola" {
        const chosen = (this.#whole().defaults as Extra).real_time_stretch;
        return chosen === "wsola" ? "wsola" : "vocoder";
    }

    set realTimeStretch(algorithm: "vocoder" | "wsola") {
        if (algorithm !== "vocoder" && algorithm !== "wsola") {
            throw new Error(`no real-time stretch ${JSON.stringify(algorithm)}: "vocoder" or "wsola"`);
        }
        const defaults: Extra = { ...(this.#whole().defaults as Extra), real_time_stretch: algorithm };
        this.editIntent({ intent: "setdefaults", defaults }, `stretch with ${algorithm} while playing`);
    }

    /**
     * **The fade every region's edge has unless the region states one**: 15 ms
     * of equal power when nothing was set, and `undefined` for none at all in
     * this multitrack, where a region that states nothing meets the silence
     * beside it as a step. A region's own {@link Region.fadeIn} and
     * {@link Region.fadeOut} win over it; one left `undefined` follows it, and
     * so is an edge the crossfade writes over. Set like any edit.
     */
    get defaultFade(): Fade | undefined {
        const fade = (this.#whole().defaults as Extra).fade as Extra | null;
        return fade === null ? undefined : Fade.read(fade);
    }

    set defaultFade(fade: Fade | undefined) {
        const defaults: Extra = {
            ...(this.#whole().defaults as Extra),
            fade: fade === undefined ? null : fade.write(),
        };
        this.editIntent({ intent: "setdefaults", defaults }, "set the default fade");
    }

    /**
     * Where the loop is, or `undefined`. Whether looping is *on* is the
     * transport's; what the multitrack holds is where.
     */
    get loopSpan(): Span | undefined {
        const span = this.#whole().loop_span as Extra | undefined;
        return span ? Span.read(span) : undefined;
    }

    set loopSpan(span: Span | undefined) {
        this.#range("loop", span);
    }

    /** Where recording punches in and out, or `undefined`. */
    get punch(): Span | undefined {
        const span = this.#whole().punch as Extra | undefined;
        return span ? Span.read(span) : undefined;
    }

    set punch(span: Span | undefined) {
        this.#range("punch", span);
    }

    #range(which: "loop" | "punch", span: Span | undefined): void {
        const intent: Extra = { intent: "setrange", range: which };
        if (span !== undefined) intent.span = span.write();
        this.editIntent(intent, `set the ${which}`);
    }
}

