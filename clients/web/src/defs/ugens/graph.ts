import { AbstractObject } from "../../base/absobject.ts";
import type { Composed, Fan } from "../../base/absobject.ts";
// The fused arithmetic that mirrors the wire is generated; `mix` folds through it.
import { BINARY, UNARY } from "../../base/builtins.ts";
import { sum3, sum4 } from "./_generated/graph.ts";
export * from "./_generated/graph.ts";

// The graph itself: a UGen node, a control, a channel list (mirrors
// `clausters/defs/ugens/graph.py`).
//
// The types every other module in this package builds on -- `Ugen` (one node,
// one output), `Control` (a def's parameter) and `ChannelList` (multichannel
// as an explicit container, never implicit expansion) -- plus the fused
// arithmetic the server has dedicated kinds for.
//
// **Composition is by method, not by operator** -- the vocabulary and the
// reason are `base/absobject`, which this branch extends. The free
// `add`/`sub`/`mul`/`div` functions at the bottom take the number-on-the-left
// case (`sub(1, sig)`), which a method cannot.

// The four arithmetic selectors keep their dedicated alias kinds, so the
// emitted graphs match the Python client's byte for byte.
const BINOP_UGEN: Record<string, string> = {
    add: "Add",
    sub: "Sub",
    mul: "Mul",
    div: "Div",
};

// Every other operator composes a generic `BinaryOpUGen`/`UnaryOpUGen` whose
// `op` is the operator **name** -- the same name the server's builtins table
// resolves, so a graph op and an off-RT value agree. The selector *is* the
// wire name (no numeric index crosses the wire).
/**
 * @internal -- the operator names a `BinaryOpUGen` may carry. Exported for
 * `defs/pv_expr`, which validates the same vocabulary per bin, as the Python
 * package keeps `_BINOP_OPS` importable for the same reason.
 */
export const BINOP_OPS = new Set([
    "mod", "pow", "min", "max", "atan2", "gt", "lt", "ge", "le", "eq", "ne",
    "bitand", "bitor", "bitxor", "lshift", "rshift", "hypot", "ring1", "ring2",
    "ring3", "ring4", "sumsqr", "difsqr", "sqrsum", "sqrdif", "absdif",
    "thresh", "clip2", "excess", "round", "trunc", "fold2", "wrap2", "gcd",
    "lcm", "hypotapx", "idiv", "roundup", "urshift", "amclip", "scaleneg",
    "firstarg",
]);
/**
 * @internal -- the range maps a `RangeMapUGen` may carry (`clausters_core`'s
 * `warp` family): the **same** function the value functions in `base/builtins`
 * compute with, so a signal mapped in a def and a fader position mapped in the
 * script land in the same place. The two bipolar maps (`range`/`exprange`) are
 * deliberately absent: they read the input's own polarity, which sclang knows
 * per UGen and this graph does not track, so the map is written with its input
 * range instead.
 */
export const MAP_OPS = new Set([
    "linlin", "linexp", "explin", "expexp", "lincurve", "curvelin",
]);
/** @internal -- the operator names a `UnaryOpUGen` may carry; see `BINOP_OPS`. */
export const UNOP_OPS = new Set([
    "neg", "abs", "sin", "cos", "tan", "asin", "acos", "atan", "exp", "exp10",
    "log",
    "log10", "log2", "sqrt", "floor", "ceil", "rint", "asint", "asfloat",
    "squared", "cubed", "recip", "frac", "sign", "sinh", "cosh", "tanh",
    "distort", "softclip", "midicps", "cpsmidi", "midiratio", "ratiomidi",
    "dbamp", "ampdb", "octcps", "cpsoct", "bitnot", "rectwindow",
    "hanwindow", "welwindow", "triwindow", "ramp", "scurve",
]);
/**
 * @internal -- the operators with two bounds, each its own UGen kind as sclang
 * names it (`Clip.ar(in, lo, hi)`): the same function `base/builtins` clips,
 * wraps or folds a value with.
 */
export const BOUND_UGEN: Readonly<Record<string, string>> = {
    clip: "Clip", wrap: "Wrap", fold: "Fold",
};
/**
 * @internal -- the random draws over a signal, composed as a `RandOpUGen` whose
 * `op` is the distribution's name (`clausters_core::math::rng::Draw`) -- sclang's
 * `sig.rand`, `sig.rrand(hi)` ... -- one new value every sample.
 */
export const DRAW_OPS = new Set([
    "rand", "rand2", "linrand", "bilinrand", "sum3rand", "coin", "rrand", "exprand",
]);

/**
 * One channel of signal: a leaf node (`Ugen`/`Control`) or a plain number (a
 * constant). What every single-channel input accepts, and what a
 * `ChannelList` holds -- the server only ever sees these.
 */
export type Channel = SynthLeaf | number;
/** What a math method accepts: a single channel, or a list of them. */
export type OpOperand = Channel | ChannelList | readonly Channel[];

/**
 * A math method's result: a list operand fans the result out, anything else
 * keeps the receiver's shape.
 */
export type OpResult<TSelf, TOther> = Composed<TSelf, TOther, ChannelFan>;

/** A list operand fans a result out into a `ChannelList`; see `Fan`. */
export type ChannelFan = Fan<ChannelList | readonly Channel[], ChannelList>;

const isLeaf = (x: unknown): x is SynthLeaf => x instanceof SynthLeaf;
/**
 * @internal -- whether an operand is a multichannel one. Exported for the
 * family modules that branch on it (`pan`'s selectors, `io`'s writers), the
 * way the Python package shares its own underscored helpers between families.
 */
export const isList = (x: unknown): x is ChannelList | readonly Channel[] =>
    x instanceof ChannelList || Array.isArray(x);

/**
 * An expression of the **UGen graph**: a `Ugen`, a `Control` or a
 * `ChannelList` of them -- something that composes a graph rather than a
 * value, and what `SynthDef` serializes. The Faust families compose their own
 * graphs (`signals`, and the box algebra once it lands), so they are peers of
 * this branch, not members of it; the name avoids `Graph*` because `GraphDef`
 * already means a configuration of member nodes wired by buses.
 *
 * The operator surface it inherits is `base/absobject`'s and is about the
 * shared builtins vocabulary rather than about UGens -- `defs/pv_expr` composes
 * the same names into a per-bin tree from the same base. What this branch adds
 * is how the n-ary operators are written as UGens: a range map is a
 * `RangeMapUGen`, a bound its `Clip`/`Wrap`/`Fold`, a draw a `RandOpUGen`.
 */
export abstract class SynthExpr<TSelf, TOperand = OpOperand>
    extends AbstractObject<TSelf, TOperand, ChannelFan> {}

/**
 * A single-channel expression: the leaves of the graph (`Ugen`, `Control`),
 * as opposed to the `ChannelList` that holds several. A leaf op against a
 * scalar or another leaf yields a `Ugen`, against a list a `ChannelList`.
 */
export abstract class SynthLeaf extends SynthExpr<Ugen> {
    protected binop<T extends OpOperand>(
        selector: string,
        other: T,
    ): OpResult<Ugen, T> {
        // A list operand fans the op out: this leaf stays on the left of
        // every pair, so it is the list that composes, with the sides
        // swapped.
        if (isList(other)) {
            return new ChannelList(other).rcomposeWith(
                selector,
                this,
            ) as OpResult<Ugen, T>;
        }
        return this.composeWith(selector, other as Channel) as OpResult<Ugen, T>;
    }

    protected unop(selector: string): Ugen {
        return this.unopWith(selector);
    }

    protected rbinop(selector: string, other: unknown): Ugen {
        if (isList(other)) {
            return new ChannelList(other).composeWith(selector, this) as unknown as Ugen;
        }
        return this.rcomposeWith(selector, other as Channel);
    }

    protected narop(
        selector: string,
        args: readonly Channel[],
        clip: string,
    ): Ugen {
        return mapUgen(this, selector, args, clip);
    }

    /** @internal -- this leaf on the **left** of a binary op. */
    composeWith(selector: string, other: Channel): Ugen {
        return leafOp(selector, this, other);
    }

    /** @internal -- this leaf on the **right** of a binary op. */
    rcomposeWith(selector: string, other: Channel): Ugen {
        return leafOp(selector, other, this);
    }

    /** @internal -- the unary op, wherever it was reached from. */
    unopWith(selector: string): Ugen {
        if (!UNOP_OPS.has(selector)) {
            throw new TypeError(`no unary UGen for operator '${selector}'`);
        }
        return new Ugen("UnaryOpUGen", [this], { op: selector });
    }

    /** This node repeated (by reference) as `n` channels -- see `dup`. */
    dup(n = 2): ChannelList {
        return new ChannelList(Array.from({ length: n }, () => this as Channel));
    }
}

/**
 * The one place a binary UGen is built: the four arithmetic selectors keep
 * their dedicated alias kinds, everything else becomes a `BinaryOpUGen`
 * carrying the operator name.
 */
/**
 * One `RangeMapUGen` over `node`. The clip rides as static config and is
 * omitted when it is the wire's own default, so a def that says nothing about
 * trimming carries nothing about it. `clip`/`wrap`/`fold` are the two-bound
 * UGen of that name instead, which has no clip mode of its own.
 */
/**
 * The value functions a graph writes with the operators it has: an angle's
 * unit is a product, a blend the line between two signals.
 */
const COMPOSED: Readonly<Record<string, (node: Channel, ...args: Channel[]) => Ugen>> = {
    degrad: (x) => leafOp("mul", x, Math.PI / 180),
    raddeg: (x) => leafOp("mul", x, 180 / Math.PI),
    blend: (x, other, frac = 0.5) => leafOp("add", x, leafOp("mul", leafOp("sub", other!, x), frac)),
};

function mapUgen(
    node: Channel,
    selector: string,
    args: readonly Channel[],
    clip: string,
): Ugen {
    const composed = COMPOSED[selector];
    if (composed !== undefined) return composed(node, ...args);
    const kind = BOUND_UGEN[selector];
    if (kind !== undefined) return new Ugen(kind, [node, ...args]);
    // One-argument draws leave the declared tail off the wire.
    if (DRAW_OPS.has(selector)) return new Ugen("RandOpUGen", [node, ...args], { op: selector });
    if (!MAP_OPS.has(selector)) {
        throw new TypeError(
            `no UGen computes '${selector}': it is a value function, which a pattern ` +
                "or a stream composes and a signal does not",
        );
    }
    return new Ugen("RangeMapUGen", [node, ...args], {
        op: selector,
        static: clip === "minmax" ? undefined : { clip },
    });
}

function leafOp(selector: string, left: Channel, right: Channel): Ugen {
    const kind = BINOP_UGEN[selector];
    if (kind !== undefined) return new Ugen(kind, [left, right]);
    if (!BINOP_OPS.has(selector)) {
        throw new TypeError(`no binary UGen for operator '${selector}'`);
    }
    return new Ugen("BinaryOpUGen", [left, right], { op: selector });
}

/**
 * One UGen node (one output). `kind` is a server UGen name; `inputs` is a
 * list of operands, each a `Ugen`, a `Control`, or a plain number (a
 * constant). Build them with the lowercase callables below rather than
 * directly.
 *
 * `rate` is the optional output calculation rate (`"ir"`/`"kr"`/`"ar"`/
 * `"dr"`); `undefined` lets the server pick the kind's default. Set it
 * fluently with `atRate`. `op` is the operator **name** carried by the
 * generic `BinaryOpUGen`/`UnaryOpUGen`; `label` is the string tag the
 * side-effect UGens carry (`sendReply`'s command name, `poll`'s label);
 * `static` holds any other non-signal fields (the delay lines' `max_delay`,
 * the spectral UGens' `fft_size`), merged verbatim into the serialized spec.
 */
export class Ugen extends SynthLeaf {
    readonly kind: string;
    readonly inputs: Channel[];
    rate?: UgenRate;
    readonly op?: string;
    readonly label?: string;
    readonly staticFields?: Record<string, unknown>;

    constructor(
        kind: string,
        inputs: readonly Channel[],
        extra: {
            rate?: UgenRate;
            op?: string;
            label?: string;
            static?: Record<string, unknown>;
        } = {},
    ) {
        super();
        this.kind = kind;
        this.inputs = [...inputs];
        const given: [string, unknown][] = [
            ...this.inputs.map((x, i): [string, unknown] => [`input ${i}`, x]),
            ...Object.entries(extra.static ?? {}),
        ];
        for (const [name, x] of given) {
            if (typeof x === "number" && !Number.isFinite(x)) {
                throw new TypeError(
                    `${name} of ${kind} is ${x}: a constant is a finite number ` +
                        "(arithmetic on a plain array is NaN; a list of channels is chans(...))",
                );
            }
        }
        this.rate = extra.rate;
        this.op = extra.op;
        this.label = extra.label;
        this.staticFields = extra.static;
    }

    /**
     * Set this UGen's output rate and return it, e.g.
     * `sine(5.0).atRate("kr")` for a control-rate LFO.
     */
    atRate(rate: UgenRate): Ugen {
        this.rate = rate;
        return this;
    }
}

/** A UGen output's calculation rate. */
export type UgenRate = "ir" | "kr" | "ar" | "dr";

/** Control types the server accepts (with their spellings). */
export type ControlRate = "kr" | "control" | "tr" | "trigger" | "ir" | "scalar";

const CONTROL_RATES = new Set([
    "kr", "control", "tr", "trigger", "ir", "scalar",
]);

/** How a control is drawn (see `Control`); every key optional. */
export interface ControlDisplay {
    min?: number;
    max?: number;
    step?: number;
    warp?: "linear" | "exp";
    unit?: string;
    /** What it is of an equalizer's band: `"low freq low_shelf"`. */
    band?: string;
}

/** A control's options: its type, its lag and how it is drawn. */
export interface ControlOptions extends ControlDisplay {
    rate?: ControlRate;
    lag?: number;
    lagDown?: number;
}

/**
 * A named control (a `/synth_new`/`/node_set` parameter) with a default and an
 * optional **type** and **lag**, mirroring the server's control types:
 *
 * - `rate: "tr"` -- a **trigger**: an `/node_set` holds for one block, then the
 *   server resets it to 0 (drives an `envGen` gate, a sample-and-hold).
 * - `rate: "ir"` -- a **scalar**: read once at init and frozen; a later
 *   `/node_set` is ignored. As `ir` it may feed an `ir` input (`rand`, the
 *   buffer-info UGens).
 * - `lag` (seconds) -- smooth a `kr` control's changes with an implicit
 *   one-pole the server inserts; `lagDown` gives a separate downward time.
 *
 * It may also say **how it is drawn**: a `min` and a `max` (both or neither),
 * a `step`, a `warp` (`"linear"`, or `"exp"` for equal ratios over equal
 * travel, a positive range) and a `unit` (`"Hz"`). They are `display`, what
 * `edit` opens a node of the def with and what a widget built from the control
 * starts from; they never limit the control itself, which a `/node_set`
 * outside the range still sets.
 *
 * A control of an equalizer says what it is of a **band** with `band`: the
 * band's name, the part, and on one of them the band's shape
 * (`band: "low freq low_shelf"`, `band: "low gain"`). The parts are `freq` (Hz),
 * `gain` (dB), a width in one of `q`, `rq`, `octaves` and `rs` (a shelf's slope,
 * as `bLowShelf` takes it), `shape` (which one it is, by number) and `on`; the
 * shapes `peak` (the one meant by none), `low_shelf`, `high_shelf`, `low_pass`,
 * `high_pass`, `band_pass`, `notch` and `mid` (`midEq`'s). A view of the def
 * then draws the curve of its bands, a point for each.
 *
 * Used as a UGen input it serializes to a `{"control": index}` reference;
 * the `SynthDef` gathers the controls a graph references, in first-seen
 * order.
 */
export class Control extends SynthLeaf {
    /** How it is drawn: the display options that were given. */
    readonly display: ControlDisplay;
    readonly name: string;
    readonly default: number;
    readonly rate?: ControlRate;
    readonly lag?: number;
    readonly lagDown?: number;
    constructor(
        name: string,
        defaultValue = 0.0,
        options: ControlOptions = {},
    ) {
        super();
        const { min, max, step, warp, unit, band } = options;
        const given = { min, max, step, warp, unit, band };
        this.display = Object.fromEntries(
            Object.entries(given).filter(([, value]) => value !== undefined),
        ) as ControlDisplay;
        this.name = String(name);
        this.default = Number(defaultValue);
        this.rate = options.rate;
        this.lag = options.lag;
        this.lagDown = options.lagDown;
        if (this.rate !== undefined && !CONTROL_RATES.has(this.rate)) {
            throw new TypeError(
                `unknown control type '${this.rate}'; use one of ` +
                    `${[...CONTROL_RATES].sort().join(", ")}`,
            );
        }
        if (this.lagDown !== undefined && this.lag === undefined) {
            throw new TypeError("lagDown requires lag (the up time)");
        }
    }

    /** The full identity used to detect conflicting reuses of a name. */
    signature(): string {
        const display = Object.entries(this.display).sort(([a], [b]) => a.localeCompare(b));
        return JSON.stringify([this.default, this.rate ?? null, this.lag ?? null,
            this.lagDown ?? null, display]);
    }
}

/**
 * A named control (`/synth_new`/`/node_set` parameter). `rate` is its type (`"tr"`
 * trigger, `"ir"` scalar, or the default `kr`); `lag` (with an optional
 * `lagDown`) smooths a `kr` control. See `Control`.
 *
 * `min`, `max`, `step`, `warp` and `unit` say how it is drawn
 * (`control("freq", 440, { min: 20, max: 20000, warp: "exp", unit: "Hz" })`):
 * a node's generic editor draws it so, and so does a widget built from it.
 * They never limit the control. `band` says which part of an equalizer's band
 * it is (`band: "low freq low_shelf"`).
 */
export function control(
    name: string,
    defaultValue = 0.0,
    options: ControlOptions = {},
): Control {
    return new Control(name, defaultValue, options);
}

function checkChannel(m: unknown): Channel {
    if (m instanceof ChannelList) {
        throw new TypeError(
            "nested channel lists are not supported: mix() the inner one down " +
                "or build a flat list",
        );
    }
    if (!isLeaf(m) && typeof m !== "number") {
        throw new TypeError(`not a UGen graph node: ${String(m)}`);
    }
    return m;
}

// The four arithmetic selectors on two plain numbers are exactly JS's `+ - *
// /`, bit-identical to the core's builtins, so a constant pair folds here.
// Any other selector between two constants is the core's own builtin, the one
// the server computes with.
// `min`/`max` fold beside them for a different reason: they *select* an
// operand rather than compute one, so there is no rounding to disagree about
// and the precision question does not arise. (`abs`, in `channelUnop` below,
// is the unary of the same kind -- it only clears a sign bit.)
const NUMERIC_FOLD: Record<string, (a: number, b: number) => number> = {
    add: (a, b) => a + b,
    sub: (a, b) => a - b,
    mul: (a, b) => a * b,
    div: (a, b) => a / b,
    min: (a, b) => Math.min(a, b),
    max: (a, b) => Math.max(a, b),
};

/**
 * @internal -- a binary op between two operands either of which may be a
 * constant. Exported for the family modules that compose arithmetic of their
 * own (`filter`'s `svfMorph`), the way the Python package shares its own
 * underscored helper.
 */
export function channelBinop(a: Channel, selector: string, b: Channel): Channel {
    if (isLeaf(a)) return a.composeWith(selector, b);
    if (isLeaf(b)) return b.rcomposeWith(selector, a);
    const [x, y] = [checkChannel(a) as number, checkChannel(b) as number];
    const fold = NUMERIC_FOLD[selector] ?? BINARY[selector];
    if (fold === undefined) throw new TypeError(`no binary operator '${selector}'`);
    return fold(x, y);
}

/** @internal -- the unary counterpart of `channelBinop`. */
export function channelUnop(m: Channel, selector: string): Channel {
    if (isLeaf(m)) return m.unopWith(selector);
    const x = checkChannel(m) as number;
    if (selector === "neg") return -x;
    if (selector === "abs") return Math.abs(x);
    const fold = UNARY[selector];
    if (fold === undefined) throw new TypeError(`no unary operator '${selector}'`);
    return fold(x);
}

/**
 * An ordered list of channels -- the client's multichannel container.
 *
 * Members are `Channel`s -- a leaf (`Ugen`/`Control`) or a number. The math
 * methods map over the members and return a new `ChannelList`: a scalar
 * operand **broadcasts** to every channel, a list operand **zips**
 * channel-wise, and unequal lengths wrap the shorter one modulo.
 *
 * The container never crosses the wire: `out` and friends unroll it onto
 * consecutive buses, and the `SynthDef` serialization flattens it -- the
 * server only ever sees single-channel UGens. Feeding one to a
 * single-channel input is an error: index it or `mix` it down. Build one
 * with `dup`, `chans`, or a literal array where one is accepted.
 */
export class ChannelList<T extends Channel = Channel> extends SynthExpr<ChannelList> {
    /** The channels, in order. `T` says what they are when every one is the same kind. */
    readonly items: T[];

    constructor(items: ChannelList<T> | readonly T[]) {
        super();
        const source = items instanceof ChannelList ? items.items : items;
        const members = [...source].map(checkChannel) as T[];
        if (members.length === 0) {
            throw new TypeError("a channel list needs at least one channel");
        }
        this.items = members;
    }

    get length(): number {
        return this.items.length;
    }

    at(i: number): T {
        const got = this.items.at(i);
        if (got === undefined) throw new RangeError(`no channel ${i}`);
        return got;
    }

    [Symbol.iterator](): Iterator<T> {
        return this.items[Symbol.iterator]();
    }

    /**
     * Channel pairs for a binary op: broadcast a scalar, zip a list
     * (wrapping the shorter side modulo).
     */
    private pairs(other: OpOperand): [Channel, Channel][] {
        if (isList(other)) {
            const o = new ChannelList(other).items;
            const n = Math.max(this.items.length, o.length);
            return Array.from({ length: n }, (_unused, i): [Channel, Channel] => [
                this.items[i % this.items.length]!,
                o[i % o.length]!,
            ]);
        }
        return this.items.map((m): [Channel, Channel] => [m, other]);
    }

    /** @internal -- the leaf side of a mixed op reaches back through here. */
    composeWith(selector: string, other: OpOperand): ChannelList {
        return new ChannelList(
            this.pairs(other).map(([a, b]) => channelBinop(a, selector, b)),
        );
    }

    /** @internal -- as `composeWith`, with the operands swapped. */
    rcomposeWith(selector: string, other: OpOperand): ChannelList {
        return new ChannelList(
            this.pairs(other).map(([a, b]) => channelBinop(b, selector, a)),
        );
    }

    protected rbinop(selector: string, other: unknown): ChannelList {
        return this.rcomposeWith(selector, other as OpOperand);
    }

    protected binop<T extends OpOperand>(
        selector: string,
        other: T,
    ): OpResult<ChannelList, T> {
        return this.composeWith(selector, other) as OpResult<ChannelList, T>;
    }

    protected unop(selector: string): ChannelList {
        return new ChannelList(this.items.map((m) => channelUnop(m, selector)));
    }

    protected narop(
        selector: string,
        args: readonly Channel[],
        clip: string,
    ): ChannelList {
        return new ChannelList(
            this.items.map((m) => mapUgen(m, selector, args, clip)),
        );
    }

    /** Sets every member's output rate (see `Ugen.atRate`). */
    atRate(rate: UgenRate): ChannelList {
        for (const m of this.items) if (m instanceof Ugen) m.atRate(rate);
        return this;
    }

    /** This list folded to one channel -- see `mix`. */
    mix(): Channel {
        return mix(this);
    }
}

/** A `ChannelList` from the arguments (`chans(a, b)`) or from a single array. */
export function chans(
    ...items: readonly Channel[] | [ChannelList | readonly Channel[]]
): ChannelList {
    if (items.length === 1 && isList(items[0])) return new ChannelList(items[0]);
    return new ChannelList(items as readonly Channel[]);
}

/**
 * `x` as `n` channels.
 *
 * A graph node (or a number) is repeated **by reference** -- the graph
 * serializes it once, fanned out to every channel, so `dup(sine(440))` is a
 * cheap mono->stereo: identical channels. A **function** is called `n` times
 * -- `dup(whiteNoise, 8)` builds `n` *distinct* UGens, which is what a
 * decorrelated or detuned bank needs; duplicating a `whiteNoise` by
 * reference would give `n` copies of the same noise.
 */
export function dup<T extends Channel>(
    x: T | (() => T),
    n = 2,
): ChannelList<T> {
    if (!Number.isInteger(n) || n < 1) {
        throw new TypeError(`dup needs a positive channel count, got ${n}`);
    }
    if (typeof x === "function") {
        return new ChannelList(Array.from({ length: n }, () => x()));
    }
    return new ChannelList(Array.from({ length: n }, () => x));
}

/**
 * `x` folded to one channel by summing.
 *
 * The inverse gesture of `dup`: a `ChannelList` (or plain array) becomes one
 * signal, folded with the fused sum kinds -- `sum4`/`sum3` chunks instead of
 * an `Add` chain, so an 8-channel mix costs 2 UGens + 1, not 7. A scalar or
 * single node passes through.
 */
export function mix(x: number | readonly number[] | ChannelList<number>): number;
export function mix(x: SynthLeaf | readonly SynthLeaf[] | ChannelList<SynthLeaf>): SynthLeaf;
export function mix(x: OpOperand): Channel;
export function mix(x: OpOperand): Channel {
    if (!isList(x)) return x;
    let items = new ChannelList(x).items;
    if (items.every((m) => !isLeaf(m))) {
        return (items as number[]).reduce((total, m) => total + m, 0);
    }
    while (items.length > 1) {
        const folded: Channel[] = [];
        for (let k = 0; k < items.length; k += 4) {
            const chunk = items.slice(k, k + 4);
            if (chunk.length === 4) {
                folded.push(sum4(chunk[0]!, chunk[1]!, chunk[2]!, chunk[3]!));
            } else if (chunk.length === 3) {
                folded.push(sum3(chunk[0]!, chunk[1]!, chunk[2]!));
            } else if (chunk.length === 2) {
                folded.push(channelBinop(chunk[0]!, "add", chunk[1]!));
            } else {
                folded.push(chunk[0]!);
            }
        }
        items = folded;
    }
    return items[0]!;
}

// ---- the free binary functions (the number-on-the-left case) ----

/**
 * `a + b`, either side a node or a number -- the free form of `.add()`, for
 * when the constant is on the left.
 */
export const add = (a: OpOperand, b: OpOperand): Channel | ChannelList =>
    freeBinop("add", a, b);
/** `a - b`; see `add`. */
export const sub = (a: OpOperand, b: OpOperand): Channel | ChannelList =>
    freeBinop("sub", a, b);
/** `a * b`; see `add`. */
export const mul = (a: OpOperand, b: OpOperand): Channel | ChannelList =>
    freeBinop("mul", a, b);
/** `a / b`; see `add`. */
export const div = (a: OpOperand, b: OpOperand): Channel | ChannelList =>
    freeBinop("div", a, b);

function freeBinop(
    selector: string,
    a: OpOperand,
    b: OpOperand,
): Channel | ChannelList {
    if (isList(a)) return new ChannelList(a).composeWith(selector, b);
    if (isList(b)) return new ChannelList(b).rcomposeWith(selector, a);
    return channelBinop(a, selector, b);
}
