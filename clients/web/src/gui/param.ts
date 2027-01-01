// A parameter: one value that several widgets show and several writers set
// (mirrors `clausters/gui/param.py`).
//
// A control has a value of its own, which is enough while nothing else shows
// it. When two widgets stand for one thing (a knob and a number, a row of tabs
// and the pages under it), or a script sets what a hand also moves, the value
// gets an object of its own and the widgets name it:
//
//     const level = param(0.5, { min: 0.0, max: 1.0, label: "level" });
//     const win = await view({}, knob(level), slider(level),
//         waveform({ data: take, max: level })).open();
//
//     level.value = 0.8;                  // every view of it moves
//     level.onChange((change) => console.log(change.value));
//
// The host keeps it and decides what is shown: what a hand puts there while it
// is on one of its views, and then what its owner last said. The owner is this
// object. It answers every report once the handlers have returned, **with the
// value as they left it**, so a handler that writes another value is a snap and
// one that throws is a refusal.

import { _fromControl } from "./guidef.ts";
import type { ControlLike } from "./guidef.ts";
import type { GuiHost, PropValue } from "./host.ts";

/** What a parameter's value may be: what the prop that names it takes. */
export type ParamValue = number | string | boolean | readonly unknown[];

/** What a parameter is beside its value. */
export interface ParamOptions {
    min?: number;
    max?: number;
    curve?: number;
    warp?: "linear" | "exp";
    step?: number;
    default?: number | string;
    label?: string;
    /** A control bus that drives it, as a control's `reads`. */
    reads?: number;
    /**
     * Left out but for a def serialized to a file (`toJson`), whose ids are
     * its author's; each host it is on assigns one otherwise.
     */
    id?: number;
}

/** What a {@link Param.onChange} handler is called with. */
export interface Change {
    /** The value it has now. */
    readonly value: ParamValue;
    /**
     * `"begin"` as a hand takes it, `"end"` as the hand lets go, and
     * `"change"` for a value: those of a gesture, and one with no gesture
     * around it (a notch of the wheel, a script's).
     */
    readonly phase: "begin" | "change" | "end";
    readonly by: "hand" | "script";
}

const PROPS = ["min", "max", "curve", "warp", "step", "default", "label", "reads"];

/** One value, with the widgets that show it. Built by {@link param}. */
export class Param {
    #value: ParamValue;
    readonly #props: Record<string, unknown>;
    readonly #handlers: ((change: Change) => void)[] = [];
    /** host -> the id it goes by there. */
    readonly #ids = new Map<GuiHost, number>();
    #bound: [string, ...(number | string)[]] | null = null;
    /**
     * Whether the handlers are running: a value written meanwhile is what
     * they leave, and no change of its own.
     */
    #running = false;
    /** How a value is written where the prop takes more than one spelling. */
    #write: ((value: ParamValue) => ParamValue) | null = null;
    /**
     * The def control it was made from, which `WindowHandle.bind` wires.
     *
     * @internal
     */
    readonly control: { name: string } | null;
    /** The id it was given, for a def written to a file. */
    readonly id: number | null;

    /** @internal */
    constructor(
        value: ParamValue,
        props: Record<string, unknown>,
        control: { name: string } | null = null,
        id: number | null = null,
    ) {
        this.id = id;
        this.#value = value;
        this.#props = props;
        this.control = control;
    }

    // ---- the value ----

    /**
     * The value. Writing it moves every view, under a hand that holds one
     * until it lets go.
     */
    get value(): ParamValue {
        return this.#value;
    }

    set value(value: ParamValue) {
        const written = this.#write === null ? value : this.#write(value);
        const before = this.#value;
        this.#value = written;
        if (this.#running) return;
        this.#tell({ value: written });
        this.#run({ value: written, phase: "change", by: "script" }, before);
    }

    /**
     * What it is beside its value (`min`, `max`, `curve`, `warp`, `step`,
     * `default`, `label`, `reads`), for every view that does not state its
     * own; `value` too.
     */
    set(props: Omit<ParamOptions, "id"> & { value?: ParamValue }): this {
        const { value, ...rest } = props;
        const unknown = Object.keys(rest).filter((name) => !PROPS.includes(name));
        if (unknown.length > 0) {
            throw new TypeError(`a parameter has no ${unknown.sort().join(", ")}`);
        }
        if (value !== undefined) this.value = value;
        if (Object.keys(rest).length > 0) {
            Object.assign(this.#props, rest);
            this.#tell(rest as Record<string, PropValue>);
        }
        return this;
    }

    /**
     * Call `handler(change)` with each {@link Change} of it, a hand's and a
     * script's. The host is answered once every handler has returned, with the
     * value as it stands then. Several may listen, in the order they were
     * given; `null` clears them all.
     */
    onChange(handler: ((change: Change) => void) | null): this {
        if (handler === null) this.#handlers.length = 0;
        else this.#handlers.push(handler);
        return this;
    }

    // ---- where it goes ----

    /**
     * Give it to the audio server: a hand writes control `control` of `node`
     * (the one it was made from, when none is named), and what the node has is
     * what it shows, whoever writes it:
     *
     * ```ts
     * cutoff.bind(synth);              // param(sd.control("cutoff"))
     * level.bind(synth, "amp");
     * ```
     *
     * `node` is a `Node` or a node id; or an **address**, with the arguments
     * that go before the value, as `WidgetHandle.bind` takes one. The handlers
     * hear no hand from then on.
     */
    bind(node: { id: number } | number | string, ...control: (number | string)[]): this {
        if (typeof node === "string") {
            this.#bound = [node, ...control];
        } else {
            const name = control.length > 0 || this.control === null ? control : [this.control.name];
            if (name.length !== 1) {
                throw new Error(
                    "a parameter is bound to one control of a node: name it, " +
                        'level.bind(synth, "amp")',
                );
            }
            this.#bound = ["/node_set", typeof node === "number" ? node : node.id, name[0]!];
        }
        for (const [host, id] of this.#ids) host.bind(id, ...this.#bound);
        return this;
    }

    /** Remove its binding: the handlers hear the hand again. */
    unbind(): this {
        this.#bound = null;
        for (const [host, id] of this.#ids) host.unbind(id);
        return this;
    }

    /**
     * Free it on every host that has it: each of its views is then a control
     * of its own, where it stands.
     */
    free(): void {
        for (const [host, id] of this.#ids) host.forgetParam(id);
        this.#ids.clear();
    }

    // ---- the host's end ----

    /**
     * A prop that takes several spellings (a curve's `points`) says the one
     * the wire has.
     *
     * @internal
     */
    writtenAs(write: (value: ParamValue) => ParamValue): void {
        this.#write = write;
        this.#value = write(this.#value);
    }

    /** The id it goes by on `host`, taken the first time. @internal */
    idOn(host: GuiHost, take: () => number): number {
        let id = this.#ids.get(host);
        if (id === undefined) {
            id = this.id ?? take();
            this.#ids.set(host, id);
        }
        return id;
    }

    /** What a def declares it with. @internal */
    document(id: number): Record<string, unknown> {
        return { id, value: this.#value, ...this.#props };
    }

    /**
     * A def that declares it as `id` went to `host`, which is told what no
     * document carries: that its owner answers, and where it is bound.
     *
     * @internal
     */
    declaredOn(host: GuiHost, id: number): void {
        host.set(id, { answers: true });
        if (this.#bound !== null) host.bind(id, ...this.#bound);
    }

    /** One report of a hand: the handlers are called and it is answered. @internal */
    reported(host: GuiHost, id: number, seq: number, payload: readonly unknown[]): void {
        const before = this.#value;
        const phase = _phaseOf(payload);
        if (phase === "change") {
            this.#value = (payload.length === 1 ? payload[0] : payload.slice(1)) as ParamValue;
        }
        const reported = this.#value;
        try {
            this.#run({ value: reported, phase, by: "hand" }, before);
        } finally {
            // an answer that says no value took the one reported
            const took = this.#value === reported && phase === "change";
            host.answerParam(seq, id, took ? undefined : this.#value);
            if (phase === "change") this.#tell({ value: this.#value }, host);
        }
    }

    #tell(props: Record<string, unknown>, but?: GuiHost): void {
        for (const [host, id] of this.#ids) {
            if (host !== but) host.set(id, props as Record<string, PropValue>);
        }
    }

    /**
     * Calls the handlers, which may write another value. One that throws
     * refuses it: the value is what it was.
     */
    #run(change: Change, before: ParamValue): void {
        const wrote = change.value;
        this.#running = true;
        try {
            for (const handler of [...this.#handlers]) handler(change);
        } catch (error) {
            this.#value = before;
            throw error;
        } finally {
            this.#running = false;
            if (change.by === "script" && this.#value !== wrote) {
                this.#tell({ value: this.#value });
            }
        }
    }
}

/** Which of a parameter's reports `payload` is. @internal */
export function _phaseOf(payload: readonly unknown[]): Change["phase"] {
    const [word, writer] = payload;
    return payload.length === 2 && (word === "begin" || word === "end")
        && typeof writer === "number" ? word : "change";
}

/** `axes` with every parameter its pair names, as `named` names it. @internal */
export function _namedAxes(axes: unknown, named: (value: unknown) => unknown): unknown {
    if (typeof axes !== "object" || axes === null || axes instanceof Param) return named(axes);
    // a list (markers, sections, a map's points) stays one
    if (Array.isArray(axes)) return axes.map((value) => _namedAxes(value, named));
    return Object.fromEntries(
        Object.entries(axes).map(([key, value]) => [key, _namedAxes(value, named)]),
    );
}

/**
 * **A parameter**: one value that any widget's prop may name.
 *
 * A control whose own value names it (`knob(level)`, `choice(names, { index:
 * page })`, `bpf({ points: shape })`) is a view of it: a hand there writes it,
 * and what the control does not state itself (`min`, `max`, `curve`, `warp`,
 * `step`, `default`, `label`, `reads`) is the parameter's. Any other prop (a
 * {@link stack}'s `index`, a plot's `max`) reads it.
 *
 * `value` is a number, a string or a list, as the prop takes; or a **def's
 * control**, whose default, range and name it then takes, as {@link knob} does:
 *
 * ```ts
 * const cutoff = param(sd.control("cutoff"));
 * const win = await view({}, knob(cutoff), number(cutoff)).open();
 * win.bind(synth);
 * ```
 *
 * It belongs to the windows that name it and goes when the last one does; the
 * object outlives them, and a window opened later shows its value.
 */
export function param(
    value: ParamValue | ControlLike = 0.0,
    options: ParamOptions = {},
): Param {
    const { id = null, ...beside } = options;
    const given = Object.fromEntries(
        Object.entries(beside).filter(([, held]) => held !== undefined),
    );
    if (typeof value !== "object" || Array.isArray(value)) {
        return new Param(value as ParamValue, given, null, id);
    }
    const control = value as ControlLike;
    const { name, value: start, ...props } = _fromControl(control, given, { needsRange: false });
    return new Param((start ?? 0.0) as ParamValue, { label: name, ...props }, control, id);
}
