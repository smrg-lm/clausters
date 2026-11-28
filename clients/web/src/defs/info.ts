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

import { formatGeneral } from "../base/format.ts";

/** Any decoded OSC argument -- what a reply parser walks. */
export type ReplyArgs = readonly (number | string | boolean | null | Uint8Array)[];

/**
 * A control identifier in a reply is a name string, or an int index when the
 * server could not resolve a name.
 */
const controlKey = (key: ReplyArgs[number]): string =>
    typeof key === "string" ? key : String(Number(key));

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
 * under (`autoOrder`, `parallel`) and its children are the `Tree`'s business;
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
     * the buses imply, and the manual moves are refused there. Always `false`
     * for a synth, and for a tree read below `detail` 2, which does not carry
     * it.
     */
    autoOrder: boolean;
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
    const modes = [info.autoOrder ? "auto" : "", info.parallel ? "parallel" : ""]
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

/** An empty record, which the parsers fill in. */
function emptyNode(id: number): NodeInfo {
    return {
        id,
        parent: -1,
        prev: -1,
        next: -1,
        isGroup: false,
        exists: true,
        head: -1,
        tail: -1,
        name: "",
        autoOrder: false,
        parallel: false,
        defname: "",
        controls: {},
        maps: [],
        reads: "-",
        writes: "-",
    };
}

/**
 * The argument at `i`, or a refusal where the reply ended before it: a short
 * reply is malformed, never a record of what it did not say.
 */
function at(args: ReplyArgs, i: number): ReplyArgs[number] {
    if (i >= args.length) {
        throw new RangeError(`the reply ended before argument ${i}`);
    }
    return args[i]!;
}

/** `numControls` then (name|index, value) pairs. */
function parseControls(args: ReplyArgs, i: number): [Record<string, number>, number] {
    const count = Number(at(args, i++));
    const controls: Record<string, number> = {};
    for (let c = 0; c < count; c++) {
        controls[controlKey(at(args, i++))] = Number(at(args, i++));
    }
    return [controls, i];
}

/** `numMaps` then (control, bus, audio) triples. */
function parseMaps(args: ReplyArgs, i: number): [NodeMap[], number] {
    const count = Number(at(args, i++));
    const maps: NodeMap[] = [];
    for (let m = 0; m < count; m++) {
        maps.push({
            control: Number(at(args, i++)),
            bus: Number(at(args, i++)),
            audio: Number(at(args, i++)) !== 0,
        });
    }
    return [maps, i];
}

/**
 * One `/node_query.reply` reply. `isGroup` -1 is how the server says the node is not
 * there.
 */
export function parseNodeInfo(args: ReplyArgs): NodeInfo {
    const info = emptyNode(Number(at(args, 0)));
    const kind = Number(at(args, 4));
    if (kind < 0) {
        info.exists = false;
        return info;
    }
    info.parent = Number(at(args, 1));
    info.prev = Number(at(args, 2));
    info.next = Number(at(args, 3));
    if (kind === 1) {
        info.isGroup = true;
        info.head = Number(at(args, 5));
        info.tail = Number(at(args, 6));
        info.name = String(at(args, 7));
        info.autoOrder = Number(at(args, 8)) !== 0;
        info.parallel = Number(at(args, 9)) !== 0;
        return info;
    }
    info.defname = String(at(args, 5));
    let i: number;
    [info.controls, i] = parseControls(args, 6);
    [info.maps, i] = parseMaps(args, i);
    info.reads = String(at(args, i));
    info.writes = String(at(args, i + 1));
    return info;
}

/**
 * Recursively parses `count` entries of a `/group_queryTree.reply` starting at
 * `i`; returns the subtrees and the next index. A synth has child-count -1.
 * Every entry is `id, childCount, name` -- the group's `/group_name` or the
 * synth's def name.
 *
 * The wire gives the nesting; the siblings and a group's head/tail follow from
 * it, so each entry comes out as complete as `Node.info` would.
 */
function parseTreeNodes(
    args: ReplyArgs,
    i: number,
    count: number,
    detail: number,
    parent: number,
): [Tree[], number] {
    const out: Tree[] = [];
    for (let n = 0; n < count; n++) {
        const id = Number(at(args, i++));
        const childCount = Number(at(args, i++));
        if (childCount === -1) {
            const info = emptyNode(id);
            info.parent = parent;
            info.defname = String(at(args, i++));
            if (detail >= 1) [info.controls, i] = parseControls(args, i);
            if (detail >= 2) {
                [info.maps, i] = parseMaps(args, i);
                info.reads = String(at(args, i++));
                info.writes = String(at(args, i++));
            }
            out.push(new Tree(info));
        } else {
            const name = String(at(args, i++));
            // The group's two modes ride at detail 2, where this reply stops
            // being scsynth's.
            let modes: [boolean, boolean] = [false, false];
            if (detail >= 2) {
                modes = [Number(at(args, i++)) !== 0, Number(at(args, i++)) !== 0];
            }
            const [kids, next] = parseTreeNodes(args, i, childCount, detail, id);
            i = next;
            const info = emptyNode(id);
            info.parent = parent;
            info.isGroup = true;
            info.name = name;
            [info.autoOrder, info.parallel] = modes;
            info.head = kids.length ? kids[0]!.info.id : -1;
            info.tail = kids.length ? kids[kids.length - 1]!.info.id : -1;
            out.push(new Tree(info, kids));
        }
    }
    out.forEach((sub, pos) => {
        sub.info.prev = pos ? out[pos - 1]!.info.id : -1;
        sub.info.next = pos + 1 < out.length ? out[pos + 1]!.info.id : -1;
    });
    return [out, i];
}

/** `/group_queryTree.reply` -> a `Tree` of `NodeInfo`. */
export function parseQueryTree(args: ReplyArgs): Tree {
    const detail = Number(at(args, 0));
    const rootId = Number(at(args, 1));
    // The queried group is a group like any other: at detail 2 its own two
    // modes follow its name, before the first child.
    const first = detail >= 2 ? 6 : 4;
    const [children] = parseTreeNodes(args, first, Number(at(args, 2)), detail, rootId);
    const root = emptyNode(rootId);
    root.isGroup = true;
    root.name = String(at(args, 3));
    if (detail >= 2) {
        root.autoOrder = Number(at(args, 4)) !== 0;
        root.parallel = Number(at(args, 5)) !== 0;
    }
    root.head = children.length ? children[0]!.info.id : -1;
    root.tail = children.length ? children[children.length - 1]!.info.id : -1;
    return new Tree(root, children);
}

/**
 * One `/def_query.reply` reply: `name, family, numControls` then per control
 * `name, default, rate, min, max, step, warp, unit, label, group, flags,
 * numLabels, label...` -- `min` equal to `max` where no range is declared, an
 * empty string where a text is not -- and for a graph port `numTargets` and the
 * target tuples after it.
 */
export function parseDefInfo(args: ReplyArgs): DefInfo {
    const name = String(at(args, 0));
    const family = String(at(args, 1));
    const count = Number(at(args, 2));
    const controls: ControlInfo[] = [];
    let i = 3;
    for (let c = 0; c < count; c++) {
        const [min, max, step] = [Number(at(args, i + 3)), Number(at(args, i + 4)), Number(at(args, i + 5))];
        // A control may end after its step, where a server that knew fewer of
        // a control's fields stops: what the reply did not reach is absent.
        const tail = (k: number, absent: number | string) => (k < args.length ? args[k] : absent);
        const text = (k: number) => String(tail(k, "")) || undefined;
        const labels = Number(tail(i + 11, 0));
        const info: ControlInfo = {
            name: String(at(args, i)),
            default: Number(at(args, i + 1)),
            rate: String(at(args, i + 2)),
            ...(min === max ? {} : { min, max }),
            ...(step ? { step } : {}),
            ...(text(i + 6) ? { warp: text(i + 6) } : {}),
            ...(text(i + 7) ? { unit: text(i + 7) } : {}),
            ...(text(i + 8) ? { label: text(i + 8) } : {}),
            group: String(tail(i + 9, "")),
            flags: Number(tail(i + 10, 0)),
            labels: args.slice(i + 12, i + 12 + labels).map(String),
        };
        i += 12 + labels;
        if (family === "graph") {
            const numTargets = Number(tail(i++, 0));
            const targets: PortTargetInfo[] = [];
            for (let t = 0; t < numTargets; t++) {
                targets.push({
                    member: Number(at(args, i)),
                    control: String(at(args, i + 1)),
                    mul: Number(at(args, i + 2)),
                    add: Number(at(args, i + 3)),
                });
                i += 4;
            }
            info.targets = targets;
        }
        controls.push(info);
    }
    return { name, family, controls, exists: family !== "" };
}

/**
 * A `/buffer_query.reply` reply, four args per buffer. `frames` -1 marks a slot with
 * nothing in it (the argument-less listing form never reports one).
 */
export function parseBufferList(args: ReplyArgs): BufferInfo[] {
    const out: BufferInfo[] = [];
    for (let i = 0; i + 3 < args.length; i += 4) {
        const frames = Number(args[i + 1]);
        out.push({
            bufnum: Number(args[i]),
            frames: Math.max(frames, 0),
            channels: Number(args[i + 2]),
            sampleRate: Number(args[i + 3]),
            exists: frames >= 0,
        });
    }
    return out;
}

/**
 * One `/ugen_query.reply` reply: ten fixed fields then `(name, default)` per named
 * input.
 */
export function parseUgenInfo(args: ReplyArgs): UgenInfo {
    const count = Number(at(args, 9));
    const inputs: UgenInput[] = [];
    for (let k = 0; k < count; k++) {
        inputs.push({
            name: String(at(args, 10 + 2 * k)),
            default: Number(at(args, 11 + 2 * k)),
        });
    }
    return {
        name: String(at(args, 0)),
        arity: Number(at(args, 1)),
        defaultRate: String(at(args, 2)),
        rates: String(at(args, 3)).split(",").filter((r) => r),
        exec: String(at(args, 4)),
        bus: String(at(args, 5)),
        needsPath: Number(at(args, 6)) !== 0,
        opFamily: String(at(args, 7)),
        spectral: String(at(args, 8)),
        inputs,
    };
}
