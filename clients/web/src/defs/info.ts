// What the server reports about its resources: the records and their parsers
// (mirrors `clausters/defs/info.py`).
//
// One rule holds for every resource the server owns -- a node, a buffer, a def:
//
// * an **Info** is a frozen-in-time record of **one** instance, identified by
//   itself (`id`, `bufnum`, `name`), carrying no server and no commands,
// * the **instance** asks about itself (`Node.info`, `Buffer.info`) and gets
//   exactly that record,
// * the **server** asks about every instance of a type (`Server.queryBuffers`,
//   `Server.queryDefs`, `Server.queryTree`) and answers with a structure of
//   those same records -- an array, or a `Tree`,
// * and a resource that is **not there** is a state, not an error: the record
//   comes back with `exists = false` rather than throwing, so one dead id
//   never aborts a query about the others.
//
// The records live here rather than next to one resource because both ends
// need them: `Server` builds them from the catalog replies, and `Node`/
// `Buffer` from their own. A bus has no record at all -- the server does not
// model one (its index and width are the client allocator's invention), which
// is why there is no `BusInfo`.

import { requireCore } from "../base/core.ts";
import { formatGeneral } from "../base/format.ts";
import { reply_read } from "../core/clausters_core_web.js";

/** Any decoded OSC argument -- what a reply parser walks. */
export type ReplyArgs = readonly (number | string | boolean | null | Uint8Array)[];

/** One inner target of a graph def's surface port, as `/def_query.reply` reports it. */
export interface PortTargetInfo {
    member: number;
    control: string;
    mul: number;
    add: number;
}

/** One entry of a def's control surface, as `queryDefs` reports it. */
export interface ControlInfo {
    name: string;
    default: number;
    /** The control type the def declared: `"kr"`, `"tr"` or `"ir"`. */
    rate: string;
    /**
     * How it is drawn, the same in every family: the range (absent where the
     * def declares none), the step (absent or zero is continuous), the warp
     * (`"exp"` for equal ratios over equal travel, else linear) and the unit.
     */
    min?: number;
    max?: number;
    step?: number;
    warp?: string;
    unit?: string;
    /** A plugin parameter's own name. */
    label?: string;
    /** The group it belongs to (a plugin's module); absent or empty for none. */
    group?: string;
    /** A plugin parameter's flags; absent or zero elsewhere. */
    flags?: number;
    /** What each step of a list is called, lowest first. */
    labels?: string[];
    /** What it is of an equalizer's band (`"low freq low_shelf"`). */
    band?: string;
    /** A graph def's port: the member controls it drives. */
    targets?: PortTargetInfo[];
}

/**
 * A def the server holds: its name, its family and its control surface. A def
 * it does not hold comes back with `exists` false and an empty family.
 */
export interface DefInfo {
    name: string;
    /** `"synth"`, `"faust"`, `"graph"` or `"plugin"` -- empty when the name is unknown. */
    family: string;
    controls: ControlInfo[];
    exists: boolean;
    /** How many channels of audio it reads (its `in`), as the catalog reads a def. */
    inputs: number;
    /** How many channels of audio it writes (its `out`). */
    outputs: number;
    /** What it is: `"effect"`, `"instrument"`, `"note_effect"`, `"analyzer"` or `"other"`; empty from a server that does not say. */
    kind: string;
    /** What it does, in the catalog's vocabulary (`"reverb"`, `"eq"`, ...). */
    tags: string[];
    /** Its second input of audio: the control that says its first bus and how many it reads; absent for a def with none. */
    sidechain?: { control: string; channels: number };
    /** For how many channels it says its gain reduction, in decibels on the control buses its `reduction` control starts at; 0 for one that does not. */
    reduction: number;
}

/**
 * A buffer the server holds: its slot and its shape. `sampleRate` is 0 while
 * unknown; a slot with nothing in it comes back with `exists` false.
 */
export interface BufferInfo {
    bufnum: number;
    frames: number;
    channels: number;
    sampleRate: number;
    exists: boolean;
}

/**
 * One named input slot of a UGen, in **wire order**.
 *
 * The wire is positional -- a def lists input values, it never names them -- so
 * this is what a palette labels an inlet with, and `default` is what to offer
 * when the user leaves the slot alone.
 */
export interface UgenInput {
    name: string;
    default: number;
}

/**
 * A UGen kind as `queryUgens` reports it, straight from the server's catalog.
 *
 * This is a **type**, not an instantiated resource: there is no handle for it
 * and so no `exists`. `arity` is the input count, or `-1` for a variadic kind
 * -- whose `inputs` then name only the fixed head (`EnvGen`'s five before the
 * envelope array). `rates` are the rates the kind may be instantiated at and
 * `defaultRate` the one a def gets by omitting `rate`. `exec`, `bus`,
 * `opFamily` and `spectral` expose the compiler's own classification; the ones
 * that do not apply are empty strings.
 */
export interface UgenInfo {
    name: string;
    arity: number;
    defaultRate: string;
    rates: string[];
    exec: string;
    bus: string;
    needsPath: boolean;
    opFamily: string;
    spectral: string;
    inputs: UgenInput[];
}

/** One live `/node_map`/`/node_mapAudio` binding: the control follows the bus. */
export interface NodeMap {
    control: number;
    bus: number;
    audio: boolean;
}

/**
 * A node the server holds -- a synth or a group -- at one moment.
 *
 * Unlike a buffer's, this record goes stale on its own: an envelope runs, a
 * mapped control follows its bus, a `doneAction` frees the node. It is a
 * photograph, which is why no handle keeps one.
 *
 * A **group** carries `head`/`tail` (`-1` when empty), the two modes it runs
 * under (`autoOrder`, `compensated`, `parallel`) and its children are the `Tree`'s business;
 * a **synth** carries `defname`, its `controls` by name,
 * its `maps` and the `reads`/`writes` bus lists the server infers (`"-"` when
 * none). A node that is gone comes back with `exists` false and nothing else
 * filled in.
 */
export interface NodeInfo {
    id: number;
    parent: number;
    prev: number;
    next: number;
    isGroup: boolean;
    exists: boolean;
    head: number;
    tail: number;
    /** A group's `/group_name`, `""` when it has none. Never a synth's. */
    name: string;
    /**
     * A group's `/group_sortMode`: the server keeps its children in the order
     * the buses imply, and a move that contradicts them is refused there.
     * Always `false` for a synth, and for a tree read below `detail` 2, which
     * does not carry it.
     */
    autoOrder: boolean;
    /**
     * Whether that mode is {@link Group.compensate}'s: the order is the
     * client's, and what each path is late by is compensated.
     */
    compensated: boolean;
    /** A group's `/group_parallel`, read the same way as `autoOrder`. */
    parallel: boolean;
    defname: string;
    controls: Record<string, number>;
    maps: NodeMap[];
    reads: string;
    writes: string;
}


// ---- the readable lines ----
//
// The Python records print two-faced: `repr` is the dataclass form and `str`
// the readable line. Here the records are **interfaces**, so they carry no
// method and cannot: the line is a free function per record, which is the same
// text from the same fields. `Tree` draws a synth by calling `formatNodeInfo`,
// so a drawn tree and a printed node can no more disagree than they can there.

/** One control of a def's surface: `freq=440 kr`, with a range and its targets. */
export function formatControlInfo(info: ControlInfo): string {
    let out = `${info.name}=${formatNumber(info.default)} ${info.rate}`;
    if (info.min !== undefined) {
        const step = info.step !== undefined ? ` step ${formatNumber(info.step)}` : "";
        out += ` [${formatNumber(info.min)}..${formatNumber(info.max ?? 0)}${step}]`;
    }
    for (const { member, control, mul, add } of info.targets ?? []) {
        out += ` -> ${member}.${control}`;
        if (mul !== 1.0 || add !== 0.0) out += `*${formatNumber(mul)}+${formatNumber(add)}`;
    }
    return out;
}

/** A def and its surface: `beep (synth): freq=440 kr, amp=0.2 kr`. */
export function formatDefInfo(info: DefInfo): string {
    if (!info.exists) return `${info.name} (not loaded)`;
    const surface = info.controls.map(formatControlInfo).join(", ") || "no controls";
    return `${info.name} (${info.family}): ${surface}`;
}

/** A buffer's slot and shape: `buffer 0: 1024 frames x 2 ch @ 48000 Hz`. */
export function formatBufferInfo(info: BufferInfo): string {
    if (!info.exists) return `buffer ${info.bufnum} (empty)`;
    const shape = `${info.frames} frames x ${info.channels} ch`;
    return `buffer ${info.bufnum}: ${shape}` +
        (info.sampleRate ? ` @ ${formatNumber(info.sampleRate)} Hz` : "");
}

/** One input slot of a UGen kind: `freq=440`. */
export function formatUgenInput(input: UgenInput): string {
    return `${input.name}=${formatNumber(input.default)}`;
}

/** A UGen kind: `Sine ar/kr (1 input: freq=440)`, with what sets it apart. */
export function formatUgenInfo(info: UgenInfo): string {
    const arity = info.arity < 0
        ? "variadic"
        : `${info.arity} input${info.arity === 1 ? "" : "s"}`;
    const slots = info.inputs.map(formatUgenInput).join(", ");
    // `normal` is the exec class of most kinds and the other three tags are
    // empty on most; only what sets a kind apart is worth a line.
    const tags = [info.exec, info.bus, info.opFamily, info.spectral]
        .filter((t) => t && t !== "normal").join(" ");
    const out = `${info.name} ${info.rates.join("/")} (${arity}` +
        (slots ? `: ${slots}` : "") + ")";
    return tags ? `${out}  ${tags}` : out;
}

/** One live mapping: `#0<-c3`. */
export function formatNodeMap(map: NodeMap): string {
    return `#${map.control}<-${map.audio ? "a" : "c"}${map.bus}`;
}

/**
 * The modes a group runs under, as the suffix its line carries: ` (auto)`,
 * ` (parallel)`, ` (auto, parallel)` or nothing at all. What is not said is the
 * default -- a group ordered by hand, one stage at a time.
 */
function groupModes(info: NodeInfo): string {
    const modes = [info.autoOrder ? "auto" : "", info.compensated ? "compensated" : "", info.parallel ? "parallel" : ""]
        .filter(Boolean);
    return modes.length ? ` (${modes.join(", ")})` : "";
}

/** A node at one moment: `1001 beep  freq=440 amp<-c3`, or a group's line. */
export function formatNodeInfo(info: NodeInfo): string {
    if (!info.exists) return `${info.id} (gone)`;
    if (info.isGroup) {
        const named = info.name ? ` "${info.name}"` : "";
        return `group ${info.id}${named}${groupModes(info)}${info.head < 0 ? " (empty)" : ""}`;
    }
    const mapped = new Map(info.maps.map((m) => [m.control, m]));
    const parts = Object.entries(info.controls).map(([name, value], i) => {
        const m = mapped.get(i);
        return m ? `${name}<-${m.audio ? "a" : "c"}${m.bus}` : `${name}=${formatNumber(value)}`;
    });
    return `${info.id} ${info.defname}` + (parts.length ? "  " + parts.join(" ") : "");
}

/**
 * The node tree from one group down: a `NodeInfo` plus its children.
 *
 * The structure is the only thing the tree adds -- every entry is the same
 * record `Node.info` returns, so reading a tree needs no follow-up query. The
 * queried group is the root, and its own `parent`/`prev`/`next` are unknown
 * (`-1`): the reply starts at it, so it has no siblings to report.
 *
 * Where the Python client splits `repr` from `str`, this one splits the
 * object from its `toString()`: logging a `Tree` shows the data, `String(tree)`
 * (or a template literal) draws it indented.
 */
export class Tree {
    readonly info: NodeInfo;
    readonly children: Tree[];

    constructor(info: NodeInfo, children: Tree[] = []) {
        this.info = info;
        this.children = children;
    }

    /** The node this subtree is rooted at. */
    get id(): number {
        return this.info.id;
    }

    /** Yields every `NodeInfo` in the tree, depth-first, this one first. */
    *walk(): Generator<NodeInfo> {
        yield this.info;
        for (const child of this.children) yield* child.walk();
    }

    /** The subtree rooted at `id`, or `undefined`. */
    find(node: number | { id: number }): Tree | undefined {
        const wanted = typeof node === "number" ? node : node.id;
        for (const sub of this.subtrees()) {
            if (sub.info.id === wanted) return sub;
        }
        return undefined;
    }

    private *subtrees(): Generator<Tree> {
        yield this;
        for (const child of this.children) yield* child.subtrees();
    }

    /** The tree drawn indented, one line per node. */
    toString(): string {
        return this.lines(0).join("\n");
    }

    private lines(depth: number): string[] {
        const pad = "  ".repeat(depth);
        const info = this.info;
        if (info.isGroup) {
            // The children are the tree's own knowledge, so emptiness is read
            // from them rather than from the record's `head` -- the one line a
            // group's own formatter cannot write for it.
            const named = info.name ? ` "${info.name}"` : "";
            const head = `${pad}group ${info.id}${named}${groupModes(info)}`
                + (this.children.length ? "" : " (empty)");
            return [head, ...this.children.flatMap((c) => c.lines(depth + 1))];
        }
        return [pad + formatNodeInfo(info)];
    }
}

/**
 * Python's `%g`, which is what every record line here is written against --
 * exported because the GUI's own record (`formatWidgetInfo`) prints values off
 * the same wire and has to round them the same way.
 *
 * It is the reference client's rounding and not `toPrecision`'s: an exact tie
 * goes to the even digit, and an exponent is written where `%g` writes one
 * (`base/format.ts`).
 */
export function formatNumber(value: number): string {
    return formatGeneral(value);
}

/** A reply's record as the core writes it: plain data, field by field. */
type Fields = Record<string, unknown>;

/**
 * **A server reply read by the core** (`clausters_core::wire::replies`), the one
 * reader the GUI host and the Python client read it with too: `reply` names
 * which (`"node"`, `"tree"`, `"def"`, `"buffers"`, `"ugen"`). A number JSON
 * cannot write crosses as `"NaN"`, `"Infinity"` or `"-Infinity"`, both ways,
 * which `Number` reads back. Throws on a reply the core refuses.
 */
function readReply(reply: string, args: ReplyArgs): unknown {
    requireCore("reading a server reply");
    const spelled = args.map((a) =>
        typeof a === "number" && !Number.isFinite(a) ? String(a) : a,
    );
    const answer: unknown = JSON.parse(reply_read(JSON.stringify({ reply, args: spelled })));
    if (answer !== null && typeof answer === "object" && "error" in answer) {
        throw new Error(`a ${reply} reply: ${String((answer as Fields).error)}`);
    }
    return answer;
}

/** A node's record as the core reads it. */
function nodeOf(r: Fields): NodeInfo {
    return {
        id: r.id as number,
        parent: r.parent as number,
        prev: r.prev as number,
        next: r.next as number,
        isGroup: r.is_group as boolean,
        exists: r.exists as boolean,
        head: r.head as number,
        tail: r.tail as number,
        name: r.name as string,
        autoOrder: r.auto_order as boolean,
        compensated: r.compensated as boolean,
        parallel: r.parallel as boolean,
        defname: r.defname as string,
        controls: Object.fromEntries(
            (r.controls as [string | number, unknown][]).map(([key, value]) => [
                String(key),
                Number(value),
            ]),
        ),
        maps: r.maps as NodeMap[],
        reads: r.reads as string,
        writes: r.writes as string,
    };
}

/**
 * One `/node_query.reply` reply. `isGroup` -1 is how the server says the node is not
 * there.
 */
export function parseNodeInfo(args: ReplyArgs): NodeInfo {
    return nodeOf(readReply("node", args) as Fields);
}

function treeOf(r: Fields): Tree {
    return new Tree(
        nodeOf(r.info as Fields),
        (r.children as Fields[]).map(treeOf),
    );
}

/**
 * `/group_queryTree.reply` -> a `Tree` of `NodeInfo`: every entry is `id,
 * childCount, name` (a child count of -1 is a synth), and the nesting gives
 * each its parent, its siblings and a group's head and tail.
 */
export function parseQueryTree(args: ReplyArgs): Tree {
    return treeOf(readReply("tree", args) as Fields);
}

/**
 * One `/def_query.reply` reply: `name, family, numControls` then per control
 * `name, default, rate, min, max, step, warp, unit, label, group, flags,
 * numLabels, label..., band` -- `min` equal to `max` where no range is declared, an
 * empty string where a text is not -- and for a graph port `numTargets` and the
 * target tuples after it; after the controls, the def as the catalog reads it.
 */
export function parseDefInfo(args: ReplyArgs): DefInfo {
    const r = readReply("def", args) as Fields;
    const family = r.family as string;
    const controls = (r.controls as Fields[]).map((c): ControlInfo => {
        const has = (key: string) => c[key] !== null;
        const info: ControlInfo = {
            name: c.name as string,
            default: Number(c.default),
            rate: c.rate as string,
            ...(has("min") ? { min: Number(c.min), max: Number(c.max) } : {}),
            ...(has("step") ? { step: Number(c.step) } : {}),
            ...(has("warp") ? { warp: c.warp as string } : {}),
            ...(has("unit") ? { unit: c.unit as string } : {}),
            ...(has("label") ? { label: c.label as string } : {}),
            group: c.group as string,
            flags: c.flags as number,
            labels: c.labels as string[],
            ...(has("band") ? { band: c.band as string } : {}),
        };
        if (family === "graph") {
            info.targets = (c.targets as Fields[]).map((t) => ({
                member: t.member as number,
                control: t.control as string,
                mul: Number(t.mul),
                add: Number(t.add),
            }));
        }
        return info;
    });
    return {
        name: r.name as string,
        family,
        controls,
        exists: r.exists as boolean,
        inputs: r.inputs as number,
        outputs: r.outputs as number,
        kind: r.kind as string,
        tags: r.tags as string[],
        ...(r.sidechain ? { sidechain: r.sidechain as { control: string; channels: number } } : {}),
        reduction: r.reduction as number,
    };
}

/**
 * A `/buffer_query.reply` reply, four args per buffer. `frames` -1 marks a slot with
 * nothing in it (the argument-less listing form never reports one).
 */
export function parseBufferList(args: ReplyArgs): BufferInfo[] {
    return (readReply("buffers", args) as Fields[]).map((b) => ({
        bufnum: b.bufnum as number,
        frames: b.frames as number,
        channels: b.channels as number,
        sampleRate: Number(b.sample_rate),
        exists: b.exists as boolean,
    }));
}

/**
 * One `/ugen_query.reply` reply: ten fixed fields then `(name, default)` per named
 * input.
 */
export function parseUgenInfo(args: ReplyArgs): UgenInfo {
    const r = readReply("ugen", args) as Fields;
    return {
        name: r.name as string,
        arity: r.arity as number,
        defaultRate: r.default_rate as string,
        rates: r.rates as string[],
        exec: r.exec as string,
        bus: r.bus as string,
        needsPath: r.needs_path as boolean,
        opFamily: r.op_family as string,
        spectral: r.spectral as string,
        inputs: (r.inputs as Fields[]).map((i) => ({
            name: i.name as string,
            default: Number(i.default),
        })),
    };
}
