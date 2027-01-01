// Building GuiDefs the way defs are built (mirrors `clausters/gui/guidef.py`).
//
// A GuiDef is the GUI analogue of a `SynthDef`/`GraphDef`: a tree of
// `{id, type, ...props, children}` nodes serialized to JSON and carried inside
// one OSC argument. These helpers compose that tree as plain objects -- they
// are **host-agnostic**, just as building a `SynthDef` is server-agnostic;
// only `GuiHost` knows how to send one. The root node carries no `id` (it
// comes from the `/gui_def <id>` argument); every child carries its own.
//
// **The option names are this language's, the props are the wire's.** Each
// builder takes camelCase options (`textSize`, `baseBucket`, `selStart`) and
// writes the host's snake_case props -- the same split the def builders keep,
// so the JSON is identical to the Python client's while the surface reads as
// TypeScript. A prop this client does not know yet (a newer host's) can be
// passed straight through under its wire name.
//
// **Ids and names.** Widget ids live in one namespace per host, across all
// windows. Leave `id` out and `GuiHost.open`/`define` assigns a host-unique
// one, writing it into your object in place; or pass small ints yourself (the
// allocator starts at 1000, so hand-picked ids below that never collide).
// Better still, pass `name: "cutoff"` to any builder and address the widget by
// that name through the window handle -- the name is **client-only** and is
// stripped from the JSON by `toJson`.
//
// **Numbers.** JSON from JavaScript has one number type, so `480` and `480.0`
// serialize the same; the host reads every continuous prop as a float and
// every id/index prop as an integer, so the tree means the same thing it does
// from Python.

import { envToPoints, pointsToEnv } from "../defs/ugens/index.ts";
import { resolveCurve } from "../defs/ugens/env.ts";
import type { Curve } from "../defs/ugens/index.ts";
import { samplesToBlob } from "../base/bulk.ts";
import { readFileAt, writeFileAt } from "../base/files.ts";
import { Peaks } from "../data/peaks.ts";
import { stftCache } from "../data/stft.ts";
import type { StftOptions } from "../data/stft.ts";
import type { TempoMap } from "../base/time.ts";
import type { GuiHost, PropValue, Stage } from "./host.ts";
import type { WindowHandle } from "./handle.ts";
import type { Page } from "../notation/engraver.ts";
import { _namedAxes, Param, param } from "./param.ts";

export { envToPoints, pointsToEnv };
export type { Curve };

/**
 * One node of a GuiDef tree: its `type`, its props, and (for a container)
 * its `children`. `name` is the client-only handle name, never on the wire.
 *
 * Every builder returns a {@link View}, which is this shape with a name index
 * and an `open` on it; the interface stays because a hand-written object
 * literal is still a legal tree everywhere one is taken.
 */
export interface GuiNode {
    type: string;
    id?: number;
    name?: string;
    children?: GuiNode[];
    [prop: string]: unknown;
}

/**
 * Inline `data` ceiling: at most this many floats ride the GuiDef JSON.
 * Anything longer travels as a **blob** beside it -- the bulk path, where the
 * samples are bytes rather than JSON numbers. The same number the Python
 * client uses, so a source of the same length makes the same decision in both.
 */
export const INLINE_MAX = 2048;

/**
 * The sample prop names a {@link Source} may stand in for: the logical one
 * (`data`, "the samples") and the carriers themselves, so a tree written the
 * long way can adopt a source without moving the option.
 */
export const SOURCE_PROPS = ["data", "blob", "path", "cache", "buffer"] as const;

/**
 * **The samples the host is already drawing**, as a `data` option: what a
 * redraw says in place of re-sending them.
 *
 * A `/gui_def` names every widget in the subtree it redraws, and a clip's
 * samples are the largest payload in the system -- so a lane redrawn because one
 * clip moved would carry every other clip's audio with it. `data: KEEP` names
 * that audio instead: the widget is described in full, its bulk is not, and the
 * host carries the run it is already holding onto the widget that kept its
 * identity (which is what a widget id naming what it draws is for).
 *
 * It is only ever an answer about a widget the host **has**. A def that says it
 * about one that is new names bulk nobody holds, and the host says so and draws
 * an empty picture rather than inventing one.
 *
 * ```ts
 * lane.set(clip({ id: clipId, offset: beat, dur: length, data: KEEP }));
 * ```
 */
export const KEEP = "keep";

/**
 * The **structure** prop names a {@link Source} may stand in for -- the heavy
 * props that carry a payload rather than a scalar and are not samples. Each
 * rides in the prop it is named by, so unlike the sample carriers there is
 * nothing to choose: what the source adds is that the payload stays
 * addressable after the definition is written. `STRUCTURES` (below, beside the
 * flat wire forms) says how each one normalizes.
 */
export const STRUCTURE_PROPS = [
    "points", "notes", "osc", "boxes", "cords", "display_list",
] as const;

/** How a payload travels: a sample carrier, or the structure prop it is. */
export type Carrier = (typeof SOURCE_PROPS)[number] | (typeof STRUCTURE_PROPS)[number];

/**
 * The payload a view draws, as something you hold -- and can change.
 *
 * A widget's heavy props are the ones that carry a **payload rather than a
 * scalar**, and there are two families of them. The samples of a signal view,
 * which the wire spells several ways -- `data` (a small array inline in the
 * JSON), `blob` (an index into the message's trailing binary arguments), `path`
 * (a mapped raw-f32 file, native hosts only), `cache` (a prebuilt peak
 * pyramid), `buffer` (a server buffer number) -- where which one is right is a
 * question about **size and where the samples already are**, not about what is
 * being drawn, and `blob: 0` in particular is a correspondence kept by hand
 * between the widget and the `open` call that had better pass that blob first.
 * And the **structures**: a curve's `points`, a roll's `notes` and `osc`, a
 * patcher's `boxes` and `cords`, a score's `displayList` -- each of which rides
 * in its own prop and has exactly one way to travel.
 *
 * A `Source` answers it and stays addressable:
 *
 * ```ts
 * const sig = source(samples);
 * const v = view({ title: "a take" }, waveform({ name: "wave", data: sig }));
 * const win = await v.open();
 *
 * sig.set(otherSamples);      // the definition and every open view follow
 *
 * const env = source(undefined, { points: [[0.0, 0.0], [1.0, 1.0, "exp"]] });
 * await view({}, bpf({ points: env })).open();
 * env.set([[0.0, 1.0], [1.0, 0.0]]);        // the same, for a structure
 * ```
 *
 * It is the same relation a `control` has with a knob: the entry point named
 * once, and referred to instead of copied. One source in two views is **one
 * payload and two references**, which is what makes the blobs interchangeable --
 * said by the program rather than by convention, and the index assigned for
 * you.
 *
 * **The carrier is decided once**, when the source is made. For samples it is
 * decided from what it first holds: a short array stays inline, a long one
 * becomes a blob, and `set` writes through that same carrier because a widget
 * already on screen was built around it. For a structure the carrier is the
 * **prop itself**: it is normalized to its flat wire form on the way into a
 * definition and on the way out of {@link Source.set}, which sends the whole
 * list (or the engraved page) through the `/gui_set` door that prop already
 * has.
 */
export class Source {
    readonly #carrier: Carrier;
    #value: unknown;
    /** Whether the payload is a structure (its own prop) rather than samples. */
    readonly #structure: boolean;
    readonly #fixed: Props;
    /**
     * `{node, prop}` for every node this source was placed in -- the definitions
     * it feeds, rewritten by `set` so a later `open` sends what it holds now.
     */
    readonly #bound: { node: GuiNode; prop: string }[] = [];
    /**
     * `{host, id}` for every live widget drawing it, so `set` reaches what is
     * already on screen. An entry leaves when the host recycles the widget.
     */
    readonly #live: { host: GuiHost; id: number }[] = [];

    constructor(
        samples?: ArrayLike<number> | Iterable<number> | null,
        {
            buffer,
            path,
            cache,
            points,
            notes,
            osc,
            boxes,
            cords,
            displayList,
            channels,
            sampleRate,
            baseBucket,
        }: SourceInput = {},
    ) {
        const held = ([
            ["points", points], ["notes", notes], ["osc", osc], ["boxes", boxes],
            ["cords", cords], ["display_list", displayList],
        ] as const).filter(([, v]) => v !== undefined && v !== null);
        const named = [samples, buffer, path, cache].filter((x) => x !== undefined && x !== null);
        if (named.length + held.length !== 1) {
            throw new TypeError(
                "a source names its payload exactly one way: an iterable of " +
                    "floats (or buffer/path/cache for samples that already live " +
                    "somewhere the host can reach), or one of " +
                    `${STRUCTURE_PROPS.join("/")} for a structure that rides in ` +
                    "its own prop",
            );
        }
        this.#fixed = drop([
            ["channels", channels],
            ["sample_rate", sampleRate],
            ["base_bucket", baseBucket],
        ]);
        this.#structure = held.length > 0;
        if (this.#structure && Object.keys(this.#fixed).length > 0) {
            throw new TypeError(
                "channels/sampleRate/baseBucket describe samples, and this " +
                    `source carries a ${held[0]![0]} structure`,
            );
        }
        if (this.#structure) {
            this.#carrier = held[0]![0];
            this.#value = held[0]![1];
            this.props(); // normalized now, so a malformed structure is caught here
        } else if (buffer !== undefined && buffer !== null) {
            this.#carrier = "buffer";
            this.#value = buffer;
        } else if (path !== undefined && path !== null) {
            this.#carrier = "path";
            this.#value = path;
        } else if (cache !== undefined && cache !== null) {
            this.#carrier = "cache";
            this.#value = cache;
        } else {
            const values = [...(samples as Iterable<number>)].map(Number);
            if (values.length <= INLINE_MAX) {
                this.#carrier = "data";
                this.#value = values;
            } else {
                this.#carrier = "blob";
                this.#value = samplesToBlob(values);
            }
        }
    }

    /**
     * How this payload travels: for samples `"data"`, `"blob"`, `"path"`,
     * `"cache"` or `"buffer"`; for a structure the **prop itself**
     * (`"points"`, `"notes"`, `"osc"`, `"boxes"`, `"cords"`,
     * `"display_list"`), which is the only way it can travel. Decided when the
     * source is made and fixed for its life.
     */
    get carrier(): Carrier {
        return this.#carrier;
    }

    /** The blob bytes this source rides in, for a `blob` carrier. @internal */
    get bytes(): Uint8Array | null {
        return this.#carrier === "blob" ? (this.#value as Uint8Array) : null;
    }

    /**
     * The wire props this source expands to -- what a builder puts into the node
     * in place of the prop it was passed as. A `blob` source expands to its
     * fixed props only: the index is the position its bytes take in the
     * `/gui_def` message, which `GuiHost.open` assigns. A structure is
     * normalized here, so a definition carries the same flat form it would have
     * carried written out by hand.
     */
    props(): Props {
        if (this.#structure) return STRUCTURES[this.#carrier]!.props(this.#value);
        if (this.#carrier === "blob") return { ...this.#fixed };
        return { [this.#carrier]: this.#value, ...this.#fixed } as Props;
    }

    /**
     * The node keys this source's expansion occupies, so a rewrite clears
     * exactly what the last one wrote -- the five carriers for samples (they are
     * one slot spelled five ways), the prop's own keys for a structure.
     */
    slots(): readonly string[] {
        return this.#structure ? STRUCTURES[this.#carrier]!.slots : SOURCE_PROPS;
    }

    /** @internal Records a node this source feeds, so `set` rewrites it. */
    bindTo(node: GuiNode, prop: string): void {
        this.#bound.push({ node, prop });
    }

    /** @internal Records a live widget drawing this source. */
    addLive(host: GuiHost, id: number): void {
        this.#live.push({ host, id });
    }

    /** @internal Forgets a widget the host recycled. */
    dropLive(host: GuiHost, id: number): void {
        for (let i = this.#live.length - 1; i >= 0; i--) {
            const held = this.#live[i]!;
            if (held.host === host && held.id === id) this.#live.splice(i, 1);
        }
    }

    /**
     * Point this source at another payload: the **definitions** that hold it
     * are rewritten, and every widget already drawing it is told to redraw.
     *
     * A view open twice is updated twice -- the payload belongs to the
     * definition, so both instances follow; the per-instance door stays
     * `win.widget("wave").set(...)`.
     *
     * A **structure** always takes this: it is normalized the way its builder
     * would have normalized it, and rides out through the `/gui_set` door its
     * prop already has (a flat list as the JSON string a scalar-only wire
     * needs, an engraved page as the whole `display_list`). Of the sample
     * carriers only the two that **hold** the samples take it -- the inline
     * `data` and the `blob` a long payload spills to, which are this platform's
     * pair for the reference client's `data` and `path`. The carrier is fixed
     * when the source is made, there and here: a widget on screen was built
     * around it. A source that *names* samples somebody else owns (a server
     * buffer, a cache) is a reference: change them where they live and call
     * {@link Source.reload}.
     */
    set(payload: ArrayLike<number> | Iterable<number> | unknown): this {
        if (this.#structure) {
            this.#value = payload;
            const props = this.props();
            for (const { node } of this.#bound) rewriteSource(node, props, this.slots());
            const live = this.liveProps();
            for (const { host, id } of [...this.#live]) host.set(id, live);
            return this;
        }
        const samples = payload as ArrayLike<number> | Iterable<number>;
        if (this.#carrier !== "data" && this.#carrier !== "blob") {
            throw new TypeError(
                `this source names a ${this.#carrier}, which it does not own -- ` +
                    "change the samples where they live and call reload()",
            );
        }
        const values = [...(samples as Iterable<number>)].map(Number);
        if (this.#carrier === "data" && values.length > INLINE_MAX) {
            throw new RangeError(
                `${values.length} samples do not fit the inline carrier this ` +
                    `source was made with (at most ${INLINE_MAX}). A source's ` +
                    "carrier is fixed when it is made, because a widget on screen " +
                    "was built around it -- make this one from a long array, so it " +
                    "spills from the start",
            );
        }
        // A blob is rewritten **as itself**, which is what the reference client
        // does with the file it spilled to: same carrier, new bytes, and every
        // widget drawing it is pushed the samples that now hold.
        this.#value = this.#carrier === "blob" ? samplesToBlob(values) : values;
        for (const { node } of this.#bound) rewriteSource(node, this.props(), this.slots());
        const live: Record<string, PropValue> = this.#carrier === "blob"
            ? { data: this.#value as Uint8Array }
            : { data: values };
        for (const { host, id } of [...this.#live]) host.set(id, live);
        return this;
    }

    /**
     * Tell every widget drawing this source to read it again -- the samples are
     * where they were and they moved (a server buffer recorded into, a cache
     * rebuilt, a file rewritten from outside).
     */
    reload(): this {
        if (this.#structure) {
            throw new TypeError(
                `a ${this.#carrier} source holds its own payload, so there is ` +
                    "nowhere for it to have moved -- call set() with the structure " +
                    "it should draw now",
            );
        }
        for (const { host, id } of [...this.#live]) host.set(id, { reload: 1 });
        return this;
    }

    /**
     * What a `/gui_set` carries for this structure. The same props a definition
     * takes, except for an engraved page: the wire spells the page as five
     * props in a definition and as the one `display_list` live, which is the
     * host's door for replacing a drawing in place.
     */
    private liveProps(): Record<string, PropValue> {
        if (this.#carrier === "display_list") {
            // `props()` is already the drawing layers, which is exactly what a
            // live page replaces -- the client-side keys of a display list (its
            // `notes`) never ride the wire, here or in a definition.
            return { display_list: this.props() } as Record<string, PropValue>;
        }
        return this.props() as Record<string, PropValue>;
    }
}

/** What a {@link Source} may be made of: samples, or one structure. */
export interface SourceInput {
    /** A server buffer number the host reads the samples from. */
    buffer?: number;
    /** A raw little-endian f32 file the host maps (native hosts only). */
    path?: string;
    /** A prebuilt peak pyramid. */
    cache?: string;
    /** A `bpf`'s break-points. */
    points?: PointSpec;
    /** A roll's notes. */
    notes?: NoteSpec;
    /** A roll's OSC markers. */
    osc?: OscMarkSpec;
    /** A patcher's boxes. */
    boxes?: readonly unknown[];
    /** A patcher's cords. */
    cords?: readonly number[];
    /** An engraved `score` page. */
    displayList?: Record<string, unknown>;
    /** De-interleaves the samples into this many channels. */
    channels?: number;
    /** The samples' rate, which gives a time ruler its unit. */
    sampleRate?: number;
    /** The peak pyramid's base bucket. */
    baseBucket?: number;
}

/**
 * The payload a view draws, as a {@link Source} -- held, referred to, and
 * changed in place of being copied into a prop.
 *
 * For **samples**, give it an iterable of floats, or name samples that already
 * live somewhere the host can reach: `buffer` (a server buffer number), `path`
 * (a raw little-endian f32 file it maps) or `cache` (a prebuilt peak pyramid).
 * `channels` de-interleaves it, `sampleRate` gives the time ruler its unit and
 * `baseBucket` sizes the peak pyramid.
 *
 * For a **structure**, name the prop it is: `points` (a `bpf`'s break-points),
 * `notes` / `osc` (a roll's notes and markers), `boxes` / `cords` (a
 * patcher's boxes and wires) or `displayList` (an engraved `score` page). It
 * takes the same form the builder's own option takes, is normalized the same
 * way, and {@link Source.set} replaces it live:
 *
 * ```ts
 * const page = source(undefined, { displayList: engraved });
 * await view({}, score({ displayList: page, editable: true })).open();
 * page.set(reEngraved);              // after applying an edit
 * ```
 */
export function source(
    samples?: ArrayLike<number> | Iterable<number> | null,
    options: SourceInput = {},
): Source {
    return new Source(samples, options);
}

/**
 * Put `props` into `node` in place of the keys the source it belongs to
 * occupies -- its {@link Source.slots}, not every key a source could ever
 * write, so one heavy prop's source never clears another's.
 */
function rewriteSource(node: GuiNode, props: Props, slots: readonly string[]): void {
    for (const key of slots) delete node[key];
    Object.assign(node, props);
}

/** The node types that scope the names inside them (a nested view). */
const SCOPES = new Set(["window"]);

/**
 * One node of a GuiDef tree, as the thing a program composes and then opens --
 * the GUI's counterpart of a `SynthDef`.
 *
 * Built by the builders in this module, never directly: `knob(...)`,
 * `layout(a, b)` and `view(...)` all return one. Composition is nesting, and
 * the object *is* the document -- its own properties are what
 * `JSON.stringify` writes, so nothing on the wire changes:
 *
 * ```ts
 * const v = view({}, layout({ flow: "col" }, knob({ name: "freq" }), slider({ name: "amp" })));
 * v.find("freq").min = 110.0;          // still the plain node underneath
 * const w = v.open();                  // a live window
 * w.widget("freq").set({ value: 440.0 });
 * ```
 *
 * `v.type` and `v["min"]` are the document, as they have always been; the
 * *name* index is {@link View.find} / {@link View.names}, which keeps the two
 * addressings from colliding. On the live side the index is the name
 * (`w.widget("freq")`), because a `WindowHandle` has no document to index.
 */
export class View implements GuiNode {
    declare type: string;
    declare id?: number;
    declare name?: string;
    declare children?: GuiNode[];
    [prop: string]: unknown;

    /**
     * `name -> node` for this view's own scope, built once at construction
     * from the children's already-built scopes -- so composing a tree costs one
     * pass over each node, not one per lookup.
     */
    readonly #scope: Map<string, GuiNode>;

    /**
     * The def control this widget was built from (`knob(freq)`), so
     * `WindowHandle.bind` knows what it drives. Client-side only; the name is
     * all that reaches the wire.
     */
    #control: unknown = null;

    /**
     * The {@link Source} objects feeding this node's props, so opening it can
     * tell each which live widget draws it -- and, for a blob source, where its
     * bytes went in the message. Client-side only.
     */
    readonly #sources: { prop: string; source: Source }[] = [];

    /** The parameters that are this view's own. Client-side only. */
    readonly #params: Param[] = [];

    /** Build a view from the document `props`, in the order they were written. */
    constructor(props: Record<string, unknown>) {
        Object.assign(this, props);
        this.#scope = View.#scopeOf(this);
    }

    /**
     * `name -> node` for one node's scope: every named descendant, stopping
     * the descent at a nested view (which is registered by its own name and
     * keeps the names inside it).
     *
     * The node's *own* name is not in its scope -- a view is not found inside
     * itself; it is found in the scope of whatever contains it. A child built
     * as a `View` already has its scope, so a tree costs one pass per node.
     */
    static #scopeOf(node: GuiNode): Map<string, GuiNode> {
        const scope = new Map<string, GuiNode>();
        for (const child of node.children ?? []) {
            const inner = child instanceof View ? child.#scope : View.#scopeOf(child);
            if (typeof child.name === "string" && child.name) {
                View.#claim(scope, child.name, child);
            }
            if (SCOPES.has(child.type)) continue; // a nested view keeps its names
            for (const [innerName, innerNode] of inner) View.#claim(scope, innerName, innerNode);
        }
        return scope;
    }

    /** Record `name -> node`, refusing a name already taken in this scope. */
    static #claim(scope: Map<string, GuiNode>, name: string, node: GuiNode): void {
        if (scope.has(name)) {
            throw new Error(
                `duplicate widget name "${name}" in one view -- a name is how this ` +
                    "client addresses a widget, so two widgets cannot share one. " +
                    "Rename one, or put them in nested views, which scope their names.",
            );
        }
        scope.set(name, node);
    }

    /**
     * The names reachable in this view's scope, in tree order. A nested view
     * contributes its own name, not the names inside it.
     */
    names(): string[] {
        return [...this.#scope.keys()];
    }

    /**
     * The named widget in this view's scope.
     *
     * Throws if nothing carries that name here -- including when the name is
     * inside a nested view, which is a scope of its own:
     * `v.find("osc1").find("freq")`.
     */
    find(name: string): GuiNode {
        const found = this.#scope.get(name);
        if (found === undefined) {
            const here = this.names().join(", ") || "none";
            throw new Error(`no widget named "${name}" in this view (names here: ${here})`);
        }
        return found;
    }

    /** The def control this widget was built from, or `null`. */
    get control(): unknown {
        return this.#control;
    }

    /** @internal Records the control a widget builder read its props off. */
    setControl(control: unknown): this {
        this.#control = control instanceof Param ? null : control;
        return this;
    }

    /**
     * The parameters that are this view's own (`tabs`' page): each place it
     * opens in has its copy of them.
     *
     * @internal
     */
    get ownParams(): readonly Param[] {
        return this.#params;
    }

    /** @internal Records a parameter of this view's own. */
    ownParam(held: Param): this {
        this.#params.push(held);
        return this;
    }

    /** The sources feeding this node's props. @internal */
    get sources(): readonly { prop: string; source: Source }[] {
        return this.#sources;
    }

    /** @internal Records a source this node's prop was built from. */
    addSource(prop: string, held: Source): this {
        this.#sources.push({ prop, source: held });
        return this;
    }

    /** This view as the GuiDef document `/gui_def` takes (names stripped). */
    toJson(): string {
        return toJson(this);
    }

    /**
     * Open this view on a GUI host and return its `WindowHandle`.
     *
     * The resource is the subject: `view(...).open()` rather than
     * `host.open(view(...))`. `host` follows the ambient rule every other
     * visual verb follows (`plot`, `scope`) -- the one registered with
     * `setAmbientHost`, else the current or default session's host when one is
     * up, else a host the ambient layer opens on this page and owns.
     *
     * **Leaving `host` out means the ambient one, always.** A page that holds
     * a second handle which did not become the ambient one -- an
     * `attach({ adoptAmbient: false })`, a host of its own -- names it here:
     * nothing can tell which handle a window was meant for, and a window opened
     * on the wrong one draws and answers like any other, with ids out of the
     * other handle's share.
     *
     * `element` is where a page draws it: the view takes that element's box,
     * and the canvas inside it is made for you. It is the browser's own
     * argument -- the Python client's `View.open` has no counterpart for it,
     * because a script gets an OS window -- and a host reached over a socket
     * refuses one for the same reason. A page that names none gets a canvas of
     * its own, appended to the document: *a view with no element is a canvas*,
     * which is how a page finishes *a view with no parent is a window*.
     *
     * It is `async` because the page's host boots asynchronously (the core
     * wasm, the GPU device) -- the one difference from the Python client's
     * `View.open`, which has a process to talk to and nothing to await.
     */
    async open(
        element?: Stage | null,
        {
            id,
            blobs = [],
            host,
        }: { id?: number; blobs?: readonly Uint8Array[]; host?: GuiHost } = {},
    ): Promise<WindowHandle> {
        const target = host ?? (await (await import("../plot.ts"))._resolveHost());
        return target.open(this, { id, blobs, element });
    }
}



/**
 * A length a def says: a number of logical pixels, the name of a size role of
 * the host's table (`"button_h"`), or an array of names, which is their sum. A
 * number is yours; a role follows the density and the sizes in force.
 */
export type Length = number | string | string[];

/**
 * The size a text is written at: a glyph scale, or the name of a text role of
 * the host's table (`"caption_scale"`).
 */
export type TextSize = number | string;

/**
 * The options every widget takes: the client-side `id`/`name`, the place
 * props the container's layout applies (each a {@link Length}, all live via
 * `set`), the leaf style prop, and any wire prop this client does not name.
 */
export interface WidgetOptions {
    /** The widget's id; omitted, `GuiHost.open`/`define` assigns one. */
    id?: number;
    /**
     * A client-only handle name -- `win.widget("cutoff")` -- stripped from the
     * JSON.
     */
    name?: string;
    /**
     * A fixed main-axis size in a `row`/`col` (`w` in a row, `h` in a col);
     * in a `free` container, the widget's size.
     */
    w?: Length;
    h?: Length;
    /**
     * The share of the leftover a child takes in a `row`/`col`, and the way
     * to stretch a control past the size it asks for.
     *
     * The main axis resolves in one order: a fixed `w`/`h`, else an explicit
     * `weight`, else the widget's **natural size** (how big that kind of
     * widget wants to be -- a control knows, a view does not), else a share of
     * the leftover at weight 1. The cross axis always fills. A natural size
     * follows the host's sizing table, never the widget's data.
     */
    weight?: number;
    /**
     * A floor larger than the widget's own. Every widget has a floor -- the
     * smallest size it still reads at -- and no container places it under
     * that: a declared `w`/`h` or a maximum under it resolves to it.
     */
    min_w?: Length;
    min_h?: Length;
    /**
     * The most the widget takes of the room it is given: a control that
     * would fill its cell stays this size and stands where `anchor` puts it.
     * Never under the widget's floor.
     */
    max_w?: Length;
    max_h?: Length;
    /**
     * Off, the widget takes no room at all: its container leaves it out,
     * with the gap beside it, and it is neither drawn nor hit. On by
     * default; a status line with nothing to say yet starts off.
     */
    shown?: boolean;
    /**
     * Where the widget stands in a cell larger than it is: `"center"` (the
     * default), `"top"`, `"bottom"`, `"left"`, `"right"`, `"top_left"`,
     * `"top_right"`, `"bottom_left"` or `"bottom_right"`.
     */
    anchor?: string;
    /**
     * The position inside a `free` container (a child with none of these
     * overlays the whole area).
     */
    x?: Length;
    y?: Length;
    /**
     * One `"#rrggbb[aa]"`, or the name of a theme role (`"series_2"`), which
     * follows the theme, re-seeding the roles that carry this widget's
     * function: the accent family, the trace, a series' first color, a clip's
     * body. An empty string clears it.
     */
    color?: string;
    /**
     * How opaque this widget draws, `0`-`1`. Like a theme group it is a
     * **group's** property: it multiplies down the whole subtree, so a control
     * at `0.5` inside a panel at `0.5` draws at `0.25`. A negative number
     * clears it.
     *
     * It fades the flat drawing -- the chrome, the controls and the text. A
     * heavy view's picture (a waveform's trace, a spectrogram's texture, a
     * `canvas` shader) is drawn by its own pipeline and keeps its own opacity.
     */
    opacity?: number;
    /**
     * The corner radius of the boxes this widget draws, in logical pixels.
     * Unlike `opacity` it applies to this widget alone -- a rounded panel says
     * nothing about the controls in it. Each box clamps it to half its shorter
     * side, so the widget's own frame rounds while the hairlines inside it (a
     * divider, a tick, a track edge) keep their shape. A negative number
     * clears it.
     */
    radius?: number;
    /**
     * A **container's** gesture table: what a drag on it does, by modifier
     * modifier (`drag` for the plain drag, `shift`, `ctrl`, `alt`), each value an
     * ordered plan of steps -- `element` (hand the press to whatever is under
     * the cursor: a clip, a note, a box; it may decline), `pan`, `select`,
     * `locate`, `none`.
     *
     * Panning, sweeping a selection and locating the transport belong to the
     * coordinate system a container gives its contents, which is why
     * Shift+drag pans the same way over a `waveform`, a `multitrack`, a
     * `pianoroll` and a `timeruler`. A plan that consumes nothing falls
     * outward to the container around it; a table names only the modifiers it
     * changes (`{ drag: "pan", shift: "select" }`), and the vertical strip of
     * a view always pans that axis whatever the table says. The steps are
     * `element`, `pan`, `select` (the time span), `select_box` (the same sweep
     * restricted to the band of values it covered, declining where the picture
     * measures only time), `lasso` (a line drawn free-hand that selects the
     * cells inside it), `brush` (a stroke over a time-frequency picture, which
     * reports the cells it passed over and selects nothing), `locate` and
     * `none`.
     */
    gestures?: Record<string, string>;
    /**
     * `false` takes the widget out of the hand's reach: it draws in quieter
     * roles, takes no press and is no stop on the tab ring. On a container it
     * disables the whole subtree.
     */
    enabled?: boolean;
    /**
     * A short text shown over the widget once the pointer has rested on it.
     * It goes when the pointer leaves, on a press and on a key. On a button
     * that performs a `verb` the host adds the key bound to that verb after
     * the text, so a tip never states a key itself.
     */
    tip?: string;
    /**
     * The verb whose key the tip shows, for a widget a key presses that is no
     * tool: a `toggle` that latches a state, a button read by its click. The
     * host performs nothing for it; it only reads the key.
     */
    shortcut?: string;
    /**
     * A {@link menu} the secondary button (or a press held still) opens at the
     * pointer. The nearest ancestor that carries one answers, so a
     * container's context menu serves everything inside it that has none.
     */
    context?: MenuTree;
    /**
     * What the widget takes when it is dragged over it, anywhere over it:
     * `{ kind: "files", filter: ["wav", "flac"] }` takes files with those
     * extensions (every file with no `filter`), `except` names extensions
     * none of them may have, and a list of such objects takes several kinds. The host marks the widget while something it
     * takes is over it and reports `("dropped", kind, items, null)` when it
     * is let go there, the items as JSON (for files, a list of paths). An
     * element that takes a carry with a place of its own (a multitrack's
     * tracks, a file tree's folders, a code editor's text) answers first. A
     * window's `takes` is also read over the tabs of the dock's panel that
     * shows it: the gap where a tab would open is marked, and the place
     * reported is `{ tab: i }`, the gap's index among the panel's tabs.
     */
    takes?: Takes | readonly Takes[];
    /**
     * Inside a window that names a key, the name this widget's state is
     * kept under: `"name"`, or `{ name, with: "document" }` for a state its
     * window's owner keeps with the document (`"application"`, kept by the
     * host for every document, is the default). What is kept is what the
     * element declares of its state and what every widget has (a view's
     * zoom and scroll, a scroll's view, a panel's fold, a divider's size),
     * restored as a set restores it the next time the window is defined.
     */
    remember?: string | { name: string; with?: "application" | "document" };
    [prop: string]: unknown;
}

/** One kind of carry a widget {@link WidgetOptions.takes | takes}. */
export interface Takes {
    /** The carry's kind: `"files"`, `"sources"`. */
    kind: string;
    /** For files, the extensions every one must have; none takes any file. */
    filter?: readonly string[];
    /** For files, the extensions none of them may have. */
    except?: readonly string[];
}

/**
 * One entry of a {@link menu} as it rides the wire, or the string `"-"` for a
 * separator, or a plain string for an action whose label is its verb.
 */
export type MenuItem = string | Record<string, unknown>;

/** A menu: a tree of entries, the value of a `menu` or a `context` prop. */
export type MenuTree = readonly MenuItem[];

/**
 * What a `layout` shows of itself: a title strip, a frame, whether it folds
 * and how it stands, whether its gaps are dividers, whether it is a dialog.
 */
export interface GroupOptions extends ContainerOptions {
    /** A strip along the top naming the group. */
    title?: string;
    /** A line around the group. */
    frame?: boolean;
    /**
     * Makes a titled group a **section**: a press on the strip folds it to the
     * strip and unfolds it, reported as `"collapsed" 1|0`. Leave it out for a
     * group that does not fold.
     */
    collapsed?: boolean;
    /**
     * On a `row` or a `col`: the gap between two children is a **divider** a
     * drag moves. The two trade room, and on release the container reports
     * `"split" size ...`, one size per child.
     */
    split?: boolean;
    /** Makes it a **dialog** (see {@link dialog}). */
    modal?: boolean;
    /**
     * On a `row` or a `col`: each child takes **what its content wants** along
     * the strip -- a button as wide as what it says -- so only a child that
     * names a `weight` shares what is left. Without it the children with no
     * size of their own share the strip evenly, which is right for a row of
     * work surfaces and wrong for a row of tools (see {@link toolbar}).
     */
    pack?: boolean;
    /**
     * On a `col`: a **list of rows**, a line between each two, every row at
     * least a list row tall and no gap of their own -- with `frame`, the
     * design system's bordered list.
     */
    divide?: boolean;
    /**
     * **What the group stands on**, with all it holds: a role of the theme
     * (`"field"`) or a color, its corners rounded, so a section reads apart
     * from what is beside it.
     */
    ground?: string;
}

/**
 * A container's own options: how it places its children, and the theme group
 * it opens over its whole subtree.
 */
export interface ContainerOptions extends WidgetOptions {
    /** `"row"`, `"col"`, `"grid"` or `"free"`. */
    layout?: string;
    /** The inset before the children (default 6). */
    margin?: Length;
    /** The space between children (default 6). */
    gap?: Length;
    /** A fixed `grid` column count (default near-square). */
    cols?: number;
    /**
     * A partial color-role table (`{"role": "#rrggbb[aa]"}`) overlaying the
     * parent's theme for the whole subtree -- a **theme group**, recursive by
     * construction. An empty table clears it.
     */
    theme?: Record<string, string>;
    children?: readonly GuiNode[];
}

/**
 * The chrome every timeline view shares: the rulers, the selection, the
 * playhead and the shared navigation group.
 */
export interface TimelineOptions extends WidgetOptions {
    /** The time ruler: `"time"`, `"samples"`, `"beats"` or `"off"`. */
    ruler?: string;
    /**
     * **The labelled points on the time axis**: `[time, label, color]` triples
     * (label and colour optional), drawn in a **lane of their own** beside the
     * ticks, each a numbered tag pointing at its time with a line from it down
     * the views the ruler rules, as the position cursor's, and its label after
     * the tag up to the next one. Tags keep their size at every zoom and
     * overlap when zoomed out. A ruler given `markers`, even none, keeps that
     * lane, so the first one added moves nothing; one given none has no lane
     * and takes no marker by hand. A label cut at the next tag shows whole on
     * a tab of the marker's colour as the pointer reaches it.
     * **Ctrl+click** on the ruler adds one with no text, its number alone on
     * its tag, or removes the one under the pointer, and the list flows back
     * at once as a flat `"markers"` event (`time label color ...`), what the
     * owner keeps against its own document. A **double click** on one opens
     * its card over its tag (its text and its time typed in place, Tab
     * between them, and a row of colours), and Enter reports the edit the
     * same way; a **click** puts the transport at the exact time it was
     * placed at rather than at the pixel the hand landed on. What is clicked
     * is the tag, or its text, in the markers' lane, and a drag from a tag
     * carries the marker along the axis, reported the same way when the hand
     * lets go.
     */
    markers?: MarkerSpec;
    /** Labels clock time, and places a spectral frequency axis. */
    sampleRate?: number;
    /** Musical time: beats per second, the beat at sample 0, beats per bar. */
    tempo?: number;
    /**
     * **The beat-to-second map**, where the tempo changes along it.
     *
     * A beat is a logical coordinate, and `tempo` is the answer where a tempo
     * that keeps one: with a map the ruler places every tick by asking where
     * that beat actually falls, so the marks crowd through an accelerando and
     * spread through a ritardando over an axis that goes on measuring samples.
     * A map of one segment says exactly what `tempo` says, so pass one only
     * where the tempo moves.
     *
     * Takes the map itself or the JSON its `dump` writes -- a script holds one
     * and a stored def the other, and every structural prop travels as a
     * string since OSC carries no arrays.
     */
    tempoMap?: TempoMap | string;
    beatAt?: number;
    quant?: number;
    /**
     * The time selection: `selLen` is a **count of samples** and `selStart` the
     * first of them. The host snaps both, set from here or swept with the
     * pointer, so a selection never stands between two samples; a sweep takes
     * the samples it passed over, so one joins when the cursor reaches it.
     */
    selStart?: number;
    selLen?: number;
    /**
     * The selection's **second axis**: the band of values it is restricted to,
     * in the view's own domain (`min`/`max`), or an empty/inverted pair -- the
     * default -- for no restriction. A sweep with height sets them and reports
     * them as two further arguments of the `"selection"` event; a sweep along
     * one height leaves them alone and reports the two numbers it always did.
     */
    selMin?: number;
    selMax?: number;
    /**
     * A **shape** inside the rectangle of `selStart`/`selLen` by
     * `selMin`/`selMax`, as the `lasso` step draws one: a grid of cells whose
     * `bits` run along each row, the first the lowest, eight to a byte from the
     * least significant. `""` is none.
     */
    selMask?: { cols: number; rows: number; bits: number[] } | string;
    /**
     * **The position cursor** (negative = none): where a playback starts and
     * where a paste lands, in the axis' own units.
     *
     * The other line, and the one a hand *places* -- by a click that landed on
     * **nothing**: the time ruler, the slack between boxes, a grid nothing is
     * drawn on. A click *on* something is that thing's and moves no line.
     * Neither playhead prop is it: those two are one
     * line in two states (swept from the clock, or parked where the transport
     * stopped) and both say where the **music** is. This says where the
     * **reader** is, so the content never moves it, playing never moves it, and
     * it stays where it was put. Group-wide, like the rest of the axis' state.
     */
    cursor?: number;
    /**
     * The engine sample-clock value at timeline position 0 -- the playhead
     * sweeps on its own from there (negative = none).
     */
    playheadAt?: number;
    /**
     * A **static** playhead: where the transport's cursor stands while
     * nothing is sweeping (negative = none). `playheadAt` wins while it is
     * set, so a transport parks the line here when it pauses or locates.
     */
    playhead?: number;
    /**
     * The sweep's **loop region**, in the same sample units as `playhead`:
     * with a positive length the swept line wraps inside it instead of running
     * straight past, which is what a looping playback does -- so a looped
     * region is followed on the same one anchor, still with no message per
     * frame. A non-positive length is the straight pass.
     */
    playheadLoopStart?: number;
    playheadLoopLen?: number;
    /** The vertical display window (normalized; `0, 1` is the full axis). */
    yStart?: number;
    yLen?: number;
    /**
     * The shared navigation group: views declaring the same id zoom, pan,
     * select and locate as one (negative unlinks).
     */
    link?: number;
    /**
     * Whether this view's window **follows its content**. The default (`true`,
     * and what every view did before there was a switch) refits a window that
     * was showing the whole timeline when the content changes, so a view that
     * grows goes on showing all of it -- right for a monitor.
     *
     * `false` says the window is the **reader's**: the extent is still
     * registered, so the axis knows how far it can go, and nothing moves it.
     * That is what an editor wants, because there the content change is mostly
     * the reader's own edit -- undoing a trim, splitting a clip, dragging one
     * onto another lane -- and an edit that re-frames the view is the window
     * starting over under the hand that made it. It is the axis' own property,
     * so **one view asking to be left alone leaves the whole navigation group
     * alone**.
     */
    autofit?: boolean;
    /**
     * The axis pair written the long way, for a property this client does not
     * name flat yet -- `{ x: { unit: "beats", tempo: 2.0 }, y: { bit_depth: 16 } }`.
     * Merged over the flat options per axis, so what it names wins.
     */
    axes?: AxisPair;
}

/** Where a heavy view's samples come from, in the host's precedence order. */
/**
 * One part of a {@link SegmentList}: a span of a sound file, under the wire's
 * own names -- the clipboard's segment part plus where the file's peaks are.
 */
export interface SegmentListPart {
    /** The file, by an absolute path (in a page, a path in its storage). */
    path: string;
    /** The first frame of the file it reads. */
    start: number;
    /** How many frames it contributes to the list, at the list's rate. */
    frames: number;
    /** Frames of fade at its head and at its tail. */
    fade_in?: number;
    fade_out?: number;
    /** Each fade's shape, an envelope segment's by name (`"lin"` by default). */
    fade_in_shape?: { shape: string; curve?: number };
    fade_out_shape?: { shape: string; curve?: number };
    /** List channel to file channel, `-1` silent; the identity when absent. */
    channels?: readonly number[];
    /** The file's own channels, frames and rate. */
    source_channels: number;
    source_frames: number;
    source_rate: number;
    /** The file's peaks (an application measures them); absent, its samples are read. */
    peaks?: string;
    /** A number that is another once the file is written anew, which has the host read it again. */
    version?: number;
}

/**
 * **A take that is a list of segments over files**: its channels, its rate and
 * its parts in order. The host draws it from the files themselves, with no
 * server -- the peaks its window resolves, and the samples only under a zoom.
 */
export interface SegmentList {
    channels: number;
    sample_rate: number;
    parts: readonly SegmentListPart[];
}

/** The `segments` option of the views that draw a take. */
export interface SegmentsOptions {
    /**
     * **A take that is a list of segments over files**, in place of `buffer`:
     * drawn by the host from the files' peaks and, under a zoom, their
     * samples, natively from the disk and in a page from its storage. Setting
     * a new list is the same take edited: the view keeps its picture until
     * the new one has come whole.
     */
    segments?: SegmentList;
}

export interface SourceOptions extends WidgetOptions {
    // Every carrier prop also takes a {@link Source}: the logical `data` is
    // where one usually goes, and the carriers themselves accept it so a tree
    // written the long way can adopt a source without moving the option.
    /**
     * A prebuilt peak-pyramid file (fetched in the browser); the most compact
     * bulk path -- the raw samples are never loaded.
     */
    cache?: string | Source;
    /** A file of raw little-endian `f32` samples the host maps (fetches). */
    path?: string | Source;
    /** A server buffer number, pulled over the host's client leg. */
    buffer?: number | Source;
    /**
     * A short signal inline in the JSON, or {@link KEEP} -- the run the host is
     * already drawing, named rather than re-sent.
     */
    data?: readonly number[] | Float32Array | Float64Array | Source | typeof KEEP;
    /**
     * The index of a binary blob carried beside the JSON (see
     * `samplesToBlob` and `GuiHost.define`).
     */
    blob?: number | Source;
    /**
     * The interleaved channel count of `path`/`data`/`blob` (default 1);
     * every channel is kept and drawn.
     */
    channels?: number;
}

/**
 * A props object under wire names, with the options that were left out
 * dropped -- the shape every builder assembles.
 */
export type Props = Record<string, unknown>;

/** The given `[wireKey, value]` pairs, minus the ones left `undefined`. */
function drop(pairs: readonly (readonly [string, unknown])[]): Props {
    const out: Props = {};
    for (const [key, value] of pairs) {
        if (value !== undefined) out[key] = value;
    }
    return out;
}

/**
 * A boolean as the `1`/`0` the wire carries (OSC and the host have no bool),
 * or `undefined` when it was not given.
 */
function flag(value: boolean | undefined): number | undefined {
    return value === undefined ? undefined : value ? 1 : 0;
}

/**
 * A ruler switch: a named strip (`"time"`, `"hz"`, `"off"`, ...) or a boolean
 * shorthand, as the scope-family widgets accept it.
 */
function strip(value: boolean | string | undefined): string | number | undefined {
    if (value === undefined) return undefined;
    return typeof value === "string" ? value : value ? 1 : "off";
}

/**
 * A `plot`'s `view` option as the model's presentation name: the static plot
 * spelled the same choice its own way, which is the clearest single sign that
 * the six view names were points of one product all along.
 */
const PLOT_VIEW: Record<string, string> = { signal: "trace", spectrum: "spectrum" };

/**
 * The axis pair a two-axis container's chrome belongs to, written the long
 * way. Every builder that takes the chrome flat also takes this, and what is
 * named here **wins** over the flat option describing the same property -- the
 * flat keywords are the shorthand, this is the pair itself.
 */
export interface AxisPair {
    x?: Props;
    y?: Props;
}

/**
 * The axis pair `{x, y}` the chrome of a two-axis container belongs to, as
 * the one `axes` prop it rides under (or nothing, when neither side was
 * named). `x`/`y` are already the free-placement props, which is why the pair
 * nests rather than sitting bare on the node.
 *
 * `given` is the caller's own `axes` argument, merged over the flat chrome per
 * axis: an axis it names contributes its properties on top of the ones the
 * flat options wrote, and an axis it leaves out is the flat one untouched.
 */
function axes(x: Props, y: Props, given?: AxisPair): Props {
    const out: Props = {};
    const merged = {
        x: { ...x, ...(given?.x ?? {}) },
        y: { ...y, ...(given?.y ?? {}) },
    };
    if (Object.keys(merged.x).length > 0) out.x = merged.x;
    if (Object.keys(merged.y).length > 0) out.y = merged.y;
    return Object.keys(out).length > 0 ? { axes: out } : {};
}

/**
 * The children of a container, as a plain array (or absent when there are
 * none -- an empty `children` key would be noise on the wire).
 */
function kids(children: readonly GuiNode[] | undefined): GuiNode[] | undefined {
    return children && children.length > 0 ? [...children] : undefined;
}

/**
 * A generic widget node `{id?, type, ...props, children?}` -- the building
 * block every other builder wraps, and the escape hatch for a widget type
 * this client does not name yet. Everything but `id`/`name`/`children` is a
 * property, kept verbatim under the key you write.
 */
export function node(
    type: string,
    options: { id?: number; name?: string; children?: readonly GuiNode[] } & Props = {},
): View {
    const { id, name, children, ...props } = options;
    const held = new Map<string, Source>();
    for (const key of [...SOURCE_PROPS, ...STRUCTURE_PROPS]) {
        const value = props[key];
        if (value instanceof Source) {
            held.set(key, value);
            delete props[key];
        }
    }
    for (const [key, value] of Object.entries(props)) {
        if (value instanceof Source) {
            throw new TypeError(
                `${type}: a source names a view's payload, so it goes in a prop ` +
                    `that is one of ${[...SOURCE_PROPS, ...STRUCTURE_PROPS].join(", ")}` +
                    ` -- not "${key}"`,
            );
        }
    }
    const out: Record<string, unknown> = { type };
    if (id !== undefined) {
        if (!Number.isInteger(id)) {
            throw new TypeError(
                `widget id must be an integer, got ${String(id)} -- omit it to ` +
                    "let GuiHost.open assign one",
            );
        }
        out.id = id;
    }
    if (name !== undefined) out.name = name;
    Object.assign(out, props);
    const list = kids(children);
    if (list) out.children = list;
    const built = new View(out);
    for (const [key, value] of held) {
        rewriteSource(built, value.props(), value.slots());
        built.addSource(key, value);
        value.bindTo(built, key);
    }
    return built;
}

// ---- containers ----

// A GuiDef names three kinds of thing: a **container** owning 0, 1 or 2 axes,
// an **element** drawn against them, and a **control**, which is an element
// with a value and no axis. The builders here name that model; the ones below
// (`panel`, `waveform`, `timeruler`, ...) are shortcuts that build the same
// nodes with a familiar name and the props of one common case.

/** The props a container shows of itself, as the wire takes them. */
function group(
    title: string | undefined,
    frame: boolean | undefined,
    collapsed: boolean | undefined,
    modal: boolean | undefined,
    split: boolean | undefined,
    pack: boolean | undefined,
    divide?: boolean,
    ground?: string,
): (readonly [string, unknown])[] {
    return [
        ["title", title],
        ["frame", flag(frame)],
        ["collapsed", flag(collapsed)],
        ["modal", flag(modal)],
        ["split", flag(split)],
        ["pack", flag(pack)],
        ["divide", flag(divide)],
        ["ground", ground],
    ];
}

/**
 * A container with **no axes**, arranging its children by `flow`:
 * `"row"`, `"col"` (the default), `"grid"`, `"free"` -- or `"stack"`, which
 * shows one child at a time, the one `index` names, and lays out and draws
 * none of the others. A stack is not a different container: it is this one
 * with a selection instead of an arrangement.
 */
export function layout(
    options: GroupOptions & {
        /** With `flow: "stack"`, the child shown (from 0). */
        index?: number | Param;
        /** The arrangement; `layout` is accepted as its old name. */
        flow?: string;
    /**
     * Size to the content instead of to the share the layout offers: a `row`
     * adds its children up along its axis and takes the tallest across it, a
     * `col` the other way round, a `grid` counts its cells. The question
     * reaches the whole subtree, and an axis a child leaves elastic (a plane,
     * a lane, a heavy view) is one the container hands back.
     */
    hug?: boolean;
    } = {},
    ...children: GuiNode[]
): View {
    const {
        flow, index, layout: arrangement, margin, gap, cols, hug, theme,
        title, frame, collapsed, modal, split, pack, divide, ground, ...rest
    } = options;
    return node("layout", {
        ...rest,
        ...drop([
            ["flow", flow ?? arrangement],
            ["index", index],
            ["margin", margin],
            ["gap", gap],
            ["cols", cols],
            ["theme", theme],
            ["hug", flag(hug)],
            ...group(title, frame, collapsed, modal, split, pack, divide, ground),
        ]),
        children: [...(options.children ?? []), ...children],
    });
}

/** What a {@link dock} says of itself. */
export interface DockOptions {
    id?: number;
    /** The last open panel of a column folds too. */
    dockFoldLast?: boolean;
}

/**
 * A **dock** inside a window: the work and its **panels** beside it, laid
 * out as the dock of the host lays out windows.
 *
 * The first child is the work: it has no bar, and it neither folds nor
 * closes. Each other child is a panel, under a **bar** that says its `title`
 * and carries a grip, a menu and a close mark: a hand drags the line between
 * two parts to move it, drags a panel by its grip onto another's bar to join
 * its tabs or near an edge of another to stand beside it, and nothing leaves
 * the dock. What a panel says of itself is its own props: `title`; `panel`,
 * its kind, `"beside"` (the default), which takes its place in the layout, or
 * `"band"`, which takes no room (shown over the work from its edge, the work
 * keeping its size under it, as tall as what it shows until a hand drags its
 * inner edge), a panel moving only among the places of its kind and the bands
 * of one edge being tabs of one panel; `side`, the side of the work it stands
 * on at first (`"right"`, a band's default `"bottom"`, `"left"`, `"top"` or
 * `"bottom"`), the panels of one side standing one after another across it;
 * `w` (beside the work) or `h` (above or under it), how long it is across its
 * side the first time it is laid out; `dock_fold`, its panel may fold to its
 * bar; `closable`, off for no close mark; `shown`, off to hide it, on again to
 * have it stand where it stood (a close mark hides it and reports
 * `("shown", 0)` from it); `remember`, the name it is known by when the window
 * is composed again, which keeps where a hand left it.
 *
 * `dockFoldLast` lets the last open panel of a column fold too, the room under
 * the bars left empty; by default it stays open. A window composed again
 * keeps the arrangement a hand left.
 */

export function dock(options: DockOptions = {}, ...children: GuiNode[]): View {
    const { dockFoldLast, ...rest } = options;
    return node("dock", {
        ...rest,
        ...drop([["dock_fold_last", flag(dockFoldLast)]]),
        children,
    });
}

/**
 * A container with **two axes locked to one scale**: a pannable, zoomable
 * plane in content units. `axis`/`zoom` constrain it (see `scroll`), and with
 * `boxes`/`cords` it is the **patcher** -- the boxes are what the plane places
 * and the cords the wires between them, which is all `patch` ever added.
 *
 * A plane that **flows** its children (`flow: "col"` or `"row"`) is as long
 * as they are along the flow, so a list scrolls with no `contentH` named --
 * which a column of folding sections could not name anyway. With `hug` it also
 * asks for that length, as a container that hugs does, and scrolls only where
 * there is no room for all of it (see {@link scroll}).
 */
export function plane(
    options: ContainerOptions & {
        axis?: string;
        zoom?: boolean;
        contentW?: number;
        contentH?: number;
        viewX?: number;
        viewY?: number;
        viewZoom?: number;
        /** Scroll bars along the axes the plane pans (see {@link scroll}). */
        bars?: boolean;
        /** As long as its children, scrolling only where there is no room (see {@link scroll}). */
        hug?: boolean;
        flow?: string;
        boxes?: readonly unknown[] | Source;
        cords?: readonly number[] | Source;
    } = {},
    ...children: GuiNode[]
): View {
    const {
        axis, zoom, contentW, contentH, viewX, viewY, viewZoom, bars, hug, boxes, cords,
        flow, layout: arrangement, margin, gap, cols, theme, ...rest
    } = options;
    return node("plane", {
        ...rest,
        ...drop([
            ["axis", axis],
            ["zoom", flag(zoom)],
            ["content_w", contentW],
            ["content_h", contentH],
            ["view_x", viewX],
            ["view_y", viewY],
            ["view_zoom", viewZoom],
            ["boxes", held(boxes, (v) => [...v])],
            ["cords", held(cords, flatCords)],
            ["flow", flow ?? arrangement],
            ["margin", margin],
            ["gap", gap],
            ["cols", cols],
            ["theme", theme],
            ["bars", flag(bars)],
            ["hug", flag(hug)],
        ]),
        children: [...(options.children ?? []), ...children],
    });
}

/**
 * **One layer of a signal picture**, when it says more about itself than its
 * name: what it draws, and how it sits over the layer under it.
 *
 * A stack whose layers are all at their defaults is the space-separated string
 * (`"peak rms"`); this is the entry form for the rest.
 */
export interface SignalLayer {
    /**
     * What this layer draws: `"peak"`, `"rms"`, `"signal"`, `"momentary"`,
     * `"short"` or `"spectrogram"`.
     */
    draw: string;
    /** Its own weight over what is under it, `[0, 1]`. */
    alpha?: number;
    /** Whether it is drawn; a hidden layer keeps its place in the order. */
    visible?: boolean;
    /** Where anything solos, only the soloed layers are drawn. */
    solo?: boolean;
    /**
     * Which vertical it is read on: `"axis"` maps through the body's own -- and
     * is what the y ruler and the cursor read-out report -- while `"box"`
     * normalizes into the rectangle with a scale of its own. Two layers
     * claiming the axis for different quantities is refused.
     */
    y?: "axis" | "box";
}

/**
 * **The layer stack a signal view draws**, back to front: the
 * space-separated names (`"peak rms"`) for a stack at its defaults, or the
 * list where a layer states its own.
 */
export type SignalLayers = string | (string | SignalLayer)[];

/**
 * **Every view of a signal**, as the one element they are: a presentation of
 * a source, with the capabilities offered over it.
 *
 * `view` is the presentation -- `"trace"` (the default), `"spectrum"`,
 * `"spectrogram"` or `"phase"`. The source is either `bus` (with `rate`),
 * read forward-only, or the addressable `data`/`blob`/`buffer`/`path`/`cache`,
 * which is what lets a view navigate, slice and select. `navigable`,
 * `selectable` and `editable` are the capabilities over it. So
 * `signal({ view: "trace", path: take })` is the heavy waveform and
 * `signal({ view: "trace", bus: 0 })` the oscilloscope. Over
 * `view: "spectrum"` the navigable axis is **frequency**, not time: it is a
 * window the element carries alone (`axes: { x: { start, len } }`, normalized
 * over `[0, Nyquist]`, reported as `"view_x"`) and joins no navigation group,
 * and it is the one view where `navigable` is off unless asked for.
 *
 * The presentation's own parameters (`fft_size`/`window_size`, `hop`,
 * `db_floor`/`db_ceil`, `freq_scale`, `colormap`, `window_ms`, `trigger`,
 * `hold`, `averaging`, `peak_hold`) ride through under their wire names;
 * `waveform`, `plot`, `scope`, `spectrum`, `spectrogram` and `phasescope`
 * name and document the six common points of the product.
 */
export function signal(
    options: SourceOptions & SegmentsOptions & {
        view?: string;
        bus?: number;
        rate?: "audio" | "control";
        /**
         * Seconds of history the host keeps of a `bus` (0 = none, the
         * default). A forward-only source has no addressable past, which is
         * what stops it being navigable: there is nothing behind the newest
         * window to zoom out to. This supplies one, so
         * `signal({ view: "spectrogram", bus: 0, retention: 8, navigable: true })`
         * is a **waterfall** -- eight seconds of live spectrum you can zoom and
         * pan like a file. It is a policy of the axis, not of the drawing: the
         * same seconds mean the same seconds at any frame rate, FFT size or
         * hop, and a `GuiHost.set` of it resizes the history live.
         */
        retention?: number;
        /**
         * The **loudness** layer's own scale, for the `momentary` and `short`
         * measures: `loudnessTarget` is the line the curve is read against and
         * the zero of the scale (-23 LUFS, EBU R 128's programme loudness, by
         * default), `loudnessScale` how far over it the scale reaches in LU (9,
         * EBU Tech 3341's default scale, or 18; the bottom is twice that under
         * the target), `loudnessRuler` draws the layer's own LU ruler on the
         * right of the body, and `loudnessStats` writes the numbers over the
         * picture -- the integrated loudness, the range, the true peak and the
         * ratio between the last two, over the selection where there is one.
         * A loudness layer needs `sampleRate` to mean anything, since its
         * windows are counted in samples.
         */
        loudnessTarget?: number;
        /** How far over the target the LU scale reaches (see `loudnessTarget`). */
        loudnessScale?: number;
        /** Draw the layer's own LU ruler (see `loudnessTarget`). */
        loudnessRuler?: boolean;
        /** Write the loudness numbers over the picture (see `loudnessTarget`). */
        loudnessStats?: boolean;
        baseBucket?: number;
        navigable?: boolean;
        /**
         * The samples are **being written into as they are drawn** -- a take you
         * are recording. The view draws it up to the buffer's write frontier
         * and leaves the axis past it empty, rather than drawing a flat line
         * across the buffer's own zeros: past the frontier there is no
         * silence, there is nothing yet. The host cannot infer it -- a
         * frontier alone does not tell a recording from a loaded take one
         * write touched -- so the client that allocated the buffer says so.
         * Clear it when the take is finished.
         */
        fills?: boolean;
        selectable?: boolean;
        editable?: boolean;
        overlay?: boolean;
        /**
         * The channel indices a stacked view draws **folded**: a strip one
         * control tall with the channel's name and its peaks, the open rows
         * sharing the rest. A press on a strip's name reports `"unfold"
         * channel`. An open row is never thinned past three controls tall: a
         * stack that does not fit scrolls under the wheel over its vertical
         * ruler (Ctrl zooms it).
         */
        folded?: readonly number[];
        /**
         * The channel indices an edit acts on, the others drawn dimmed and
         * outside the selection's band; every one when it is empty or absent.
         * A click on a channel's ruler reports `"edit_channel" channel
         * beside`, `beside` true with Ctrl held.
         */
        edited?: readonly number[];
        /**
         * **The stack the picture is**, back to front. A layer is named by what
         * it draws: `"peak"` (the min/max envelope the signal reached), `"rms"`
         * (the symmetric body of the level it held), `"signal"` (the
         * band-limited reconstruction between the samples, drawn once they are
         * separate points, with the peaks that leave full scale marked),
         * `"momentary"` and `"short"` (the loudness curves) and
         * `"spectrogram"` (the time-frequency texture) -- as one
         * space-separated string, or as a list whose entries may say what a
         * layer does with itself ({@link SignalLayer}). The order is yours:
         * `"rms peak"` draws the level under the envelope, `"peak rms"` over
         * it. The default is the presentation's own -- `"peak rms"` for a
         * trace, `"spectrogram"` for the time-frequency view.
         *
         * A factor of the view rather than a composition of widgets: one body,
         * one axis, one ruler, one selection, one playhead and one upload,
         * with a drawing per layer over them -- two views on one rectangle are
         * not layers, the second paints its own field over the first. A peak
         * cache built before the level measure existed draws no body rather
         * than zeros, and a source that is a summary and nothing else draws no
         * `"spectrogram"` layer, since an analysis is made from samples.
         */
        layers?: SignalLayers;
        /** The same prop under its older name. */
        measure?: string;
        /**
         * **Placed inside a container that measures time**: where on that
         * container's own axis this body sits (`at`) and how much of it it
         * covers (`dur`), which is what makes it a **layer** of it rather than
         * a view filling it. A body that names neither fills what holds it,
         * and that is the ordinary one.
         */
        at?: number;
        dur?: number;
        /**
         * **This body's own window onto its samples**: the source frame it
         * reads from, and whether that window wraps past their end. A body
         * that names neither reads through the window its container states, so
         * the two are stated once where every layer of a placement reads the
         * same stretch.
         */
        start?: number;
        loop?: boolean;
        axes?: AxisPair;
        label?: string;
    } = {},
): View {
    const {
        view, cache, path, buffer, segments, data, blob, channels, bus, rate, retention,
        baseBucket, navigable, selectable, editable, overlay, folded, edited, layers, measure, fills, at, dur,
        loudnessTarget, loudnessScale, loudnessRuler, loudnessStats,
        start, loop, axes: pair, label: text, ...rest
    } = options;
    return node("signal", {
        ...rest,
        ...(pair === undefined ? {} : { axes: pair }),
        ...sourceProps({ cache, path, buffer, segments, data, blob, channels }),
        ...drop([
            ["view", view],
            ["bus", bus],
            ["rate", rate],
            ["retention", retention],
            ["base_bucket", baseBucket],
            ["navigable", flag(navigable)],
            ["fills", flag(fills)],
            ["selectable", flag(selectable)],
            ["editable", flag(editable)],
            ["overlay", flag(overlay)],
            ["folded", folded === undefined ? undefined : [...folded]],
            ["edited", edited === undefined ? undefined : [...edited]],
            ["layers", layers],
            ["measure", measure],
            ["loudness_target", loudnessTarget],
            ["loudness_scale", loudnessScale],
            ["loudness_ruler", flag(loudnessRuler)],
            ["loudness_stats", flag(loudnessStats)],
            ["at", at],
            ["dur", dur],
            ["start", start],
            ["loop", flag(loop)],
            ["label", text],
        ]),
    });
}


/**
 * One verb a window's application declares in a scope ({@link view}'s
 * `verbs`): its default chords -- one, or a list -- or those as `keys` with
 * the words a key sheet shows it with as `label`.
 */
/**
 * **One section an owner puts on its window's status bar** (the window's
 * `statusItems`): a dot, an icon, a short text, or an icon and a text; with a
 * `verb`, a click performs it as the window's menu entry naming it would.
 */
export interface StatusItem {
    /** What the list of sections hides and shows it by, in every window. */
    key: string;
    text?: string;
    /** A name of the icons the host carries. */
    icon?: string;
    /** A role of the theme a dot before the text is drawn in: `"success"`, `"warning"`, `"destructive"`. */
    dot?: string;
    /** The window's verb a click performs. */
    verb?: string;
    /** What it is, said under a resting pointer and in the list of sections. */
    tip?: string;
    /** The group it stands in: `"left"`, or `"right"` (the default). */
    side?: "left" | "right";
}

export type VerbDeclaration =
    | string
    | readonly string[]
    | { readonly keys?: string | readonly string[]; readonly label?: string };

/**
 * A view's **root**: a container that becomes an OS window (a canvas, in the
 * browser) when nothing holds it, and an ordinary component when something
 * does. It takes no id -- a root's id is the `/gui_def` argument.
 *
 * There is one node type, not two. A view with no parent is a window, so this
 * is the container to reach for when the thing being built is the whole of
 * what a window shows; nested in another view it is a panel that **scopes its
 * names** ({@link View.find}), which is what lets two copies of one strip each
 * hold their own `freq`.
 *
 * Any node opens ({@link View.open}): `knob({}).open()` is a window that is a
 * knob. Use `view()` when the window's own properties matter -- a title, a
 * size, a theme -- since a root that is not one is framed in a window that hugs
 * whatever it holds.
 *
 * `w`/`h` size the OS window (the canvas, in the browser); `layout` places
 * the children, tuned by `margin`/`gap`/`cols`. A fixed-height bar over a
 * weighted content area over a fixed status strip -- the application shell --
 * is just `view({ layout: "col" }, bar({ h: 28 }), content(), status({ h: 20 }))`.
 *
 * `window` is the older spelling of this builder and still works.
 */
export function view(
    options: ContainerOptions & {
        title?: string;
        flow?: string;
    /**
     * Size to the content instead of to the share the layout offers: a `row`
     * adds its children up along its axis and takes the tallest across it, a
     * `col` the other way round, a `grid` counts its cells. The question
     * reaches the whole subtree, and an axis a child leaves elastic (a plane,
     * a lane, a heavy view) is one the container hands back.
     */
    hug?: boolean;
    /**
     * The host's **status bar**: a band along the window's bottom edge saying
     * what it last did and what it last refused -- a stroke over samples the
     * picture is not drawing one by one, an edit an owner answered with a
     * reason. **On unless this turns it off**, and it is the host's: nothing
     * here writes to it, because the host already knows what it did and
     * sending that back
     * over the wire would be telling it something it told us. It is one
     * line: the last thing done between what the owner puts at its two ends,
     * and a click on it opens the lines kept over the bar. A right click
     * lists the bar's sections with a check each, and what a reader hides
     * there stays hidden in every window.
     */
    status?: boolean;
    /**
     * **What the owner puts on the bar**: a list of sections
     * ({@link StatusItem}), at its two ends. An owner sets it again as what
     * it says changes (`host.set(window, { status_items: [...] })`).
     *
     * ```ts
     * statusItems: [
     *     { key: "rate", text: "48 kHz", tip: "Sample rate" },
     *     { key: "restart", icon: "rotate-ccw", verb: "restart", tip: "Restart the session" },
     * ]
     * ```
     */
    statusItems?: StatusItem[];
    /**
     * **The window's owner plays it**: the space bar is then the window's own
     * `play` verb, with the loop switch (`L`) beside it, whatever the pointer
     * is over, and the host's own take monitor stays out -- what an
     * application that sounds its take through its own playback says. Off by
     * default.
     */
    plays?: boolean;
    /**
     * The **key table's scopes** in force in the window: a scope is a
     * sub-table of the host's keys (`[gui.keys.note_entry]`), and its chords
     * are read before the table's own rows -- how an application's mode has
     * keys of its own (`["score", "note_entry"]`). None by default. F1 shows
     * them -- every key in force in the window and what it does, on a sheet
     * in the middle of it that its close mark or Escape takes down.
     */
    keys?: string | readonly string[];
    /**
     * The **scopes the window's application brings**: a scope's name to its
     * verbs, each verb's default chords (one, or a list) or `{ keys, label }`
     * with the words F1 shows it with. The host lays them into its key table
     * under whatever the user bound, so a config's `[gui.keys.note_entry]`
     * still wins.
     */
    verbs?: Record<string, Record<string, VerbDeclaration>>;
    /**
     * **The window's owner is asked before it closes**: the close mark on its
     * frame (and a desktop window's Escape, with nothing open) reports the
     * window's `close` verb -- as its menu bar's entry for it, when the bar
     * has one -- instead of closing it, and the owner frees the window once
     * nothing is left to lose. Asked again before the owner has answered, it
     * closes. Off by default.
     */
    askClose?: boolean;
    /**
     * **The window's owner answers every report** of its controls
     * (`GuiHost.ack`, or `GuiHost.push` with what it has instead of the value
     * reported): a control then keeps what the hand left until the answer
     * comes, and an answer with no value took the one reported. Off by
     * default, for a script that only listens: what the hand leaves is the
     * value.
     */
    answers?: boolean;
    /**
     * **An undo order of its own**, kept by the host: what a hand does to
     * the window's controls is an entry per gesture (a hold, a run of steps
     * on one control, a field's typing, a paste), whether the control is
     * bound to the server (`GuiHost.bind`) or reports to the script, and `undo`
     * and `redo` walk it instead of reaching the owner. The target of an
     * entry is the parameter a binding writes, so two controls bound to one
     * synth control are one target. A walk writes the value the entry
     * stored, whatever the parameter holds by then; what reaches a control
     * from elsewhere (a read-back, a `host.set`) is no entry, and a node that
     * ends takes its entries out of the walk. Two windows are two orders, a
     * redefinition keeps one, and loading a stored def starts it afresh. For
     * a panel of a synth's controls, which has no document to keep a history
     * in; an application keeps its own. Off by default.
     */
    history?: boolean;
    /**
     * **The window is an application**, on a host given a dock: it opens on
     * a new page of its own, named by this (and numbered when the name is
     * taken), which holds it alone and goes as it closes. With none the
     * window is a panel, on the page shown, or on the first that is no
     * application's; a host with no dock reads nothing in it.
     */
    dockPage?: string;
    /**
     * **The edge of the dock the window stands along**, `"top"` or
     * `"bottom"`: across the dock's width, on every page and outside the
     * panels, at the height `h` it declares -- an application's bar or its
     * footer, which no hand drags and a press on which leaves the keyboard
     * where it was. Its `menu` then shares the row with its children, the
     * titles first. With none the window is a panel; a host with no dock
     * reads nothing in it.
     */
    dockEdge?: "top" | "bottom";
    /**
     * **The window is a document**: its panel shows it as a tab even when it
     * is the panel's only window, as an editor shows a single file. Without
     * it a panel of one window shows a bar with the window's title, as a
     * tool's panel does, and tabs appear when the panel holds several.
     */
    dockTab?: boolean;
    /**
     * **Its panel may fold to its bar** where it stands in a column of the
     * dock, by a fold mark after the grip. Off by default, so the panel's
     * bar is what it always was.
     */
    dockFold?: boolean;
    /**
     * **Its panel stays in the dock it is in**: no other page and no window
     * of its own. Off by default.
     */
    dockStay?: boolean;
    /** What its tab says under a resting pointer in a dock: a file's path. */
    dockTip?: string;
    /**
     * **The icon an application's page tab leads with** in a dock, a name
     * of the icons the host carries, so the kind still reads at a glance
     * beside the name of the file the window holds.
     */
    dockIcon?: string;
    /**
     * **The key the host keeps what the window was left as under**: a window
     * that names one opens at the size it was last left at, closed and
     * opened again or in the next run, over its `w`/`h` and its `hug`, and
     * its widgets that name themselves (their own `remember`) find their
     * state as it was left. It is the host's, kept beside its configuration;
     * the key is what the window is (the applications name their kind,
     * `Audio`, `Multitrack`, `Score`...). With none the window opens at what
     * it declares.
     */
    remember?: string;
    /**
     * **What its document kept** of the state of its widgets that keep with
     * the document (`remember: { name, with: "document" }`), by their names:
     * the `"kept"` event the window's owner was told last, as it wrote it
     * with the document. It is laid over those widgets as a set lays it, and
     * is not told back.
     */
    kept?: Record<string, Record<string, unknown>>;
    /**
     * **Which document the window shows**, a number of the owner's that
     * changes when it opens another. A window defined again keeps what a hand
     * made of its views (the zoom, the scroll, the selection, the height of a
     * row); defined with another `document` it keeps none of it, and what is
     * the window's stays: its panels, its sections folded.
     */
    document?: number;
    /**
     * **The child whose strip of tools is the window's header** -- a `docs`
     * element's way back and find, a `post` with `tools` -- drawn in a band
     * along the window's top rather than along the child's, and in a dock in
     * its panel's bar, so a panel has one header; where the bar shows tabs,
     * in a row under them. The panel's menu begins with the same tools.
     */
    header?: number;
    /** `false`: a hand may not close the window (in a dock, no close mark). */
    closable?: boolean;
    /** Its work has changes not kept (in a dock, a dot on its tab). */
    modified?: boolean;
    /**
     * **The owner is told when the window comes back** -- it gains or loses
     * the platform's focus, or its page is shown or hidden -- as the window's
     * `activated` verb, `1` or `0`. Off by default.
     */
    activation?: boolean;
    /**
     * **Work the owner is doing for the window**, a fraction in `0..1` with
     * `progressLabel` naming it, drawn at the right end of the status bar while
     * it is set; a negative value takes it away. An owner sets it as the work
     * goes (`host.set(window, { progress })`).
     */
    progress?: number;
    /** What {@link progress} is called on the status bar. */
    progressLabel?: string;
    /**
     * The gaps between the window's own children are dividers a drag moves,
     * as on {@link layout}.
     */
    split?: boolean;
    /**
     * The window's **menu bar**: a {@link menu} tree whose first entries are
     * the titles of a band the host draws along the top edge, each opening its
     * list under it. It is chrome, like the status bar -- not a widget, and
     * taken out of the area the children are laid out in. A pick is reported
     * by the window itself, as `"menu" verb` -- or, where the host performs
     * the verb (`cut`, `play`, `select_all`...), performed as its key would
     * be, and not reported.
     */
    menu?: MenuTree;
    /**
     * The id of the **view the window's commands address** when nothing
     * holds the focus -- a menu entry's verb, a tool's, a key's -- so a
     * window's menu acts on what it edits before a hand has been in it.
     */
    main?: number;
    /**
     * **Outlines for characters the window's text uses**: a codepoint in hex
     * (`"E1D5"`) to the SVG path of its shape, in the font's units with `y`
     * upward and 1000 to the em -- the form a `score`'s display list carries
     * its own in. Such a character is then drawn as that shape wherever text
     * is -- an `icon`, a label, a `choice`'s option, a menu entry -- which is
     * how a symbol of a music font is an icon on a machine with no face for
     * it, at the `textSize` of the widget that shows it and as wide as its own
     * shape. The table is the host's: the last outline sent for a character is
     * the one drawn, in every window.
     */
    glyphs?: Record<string, string>;
    /**
     * The `theme`'s counterpart for lengths: a partial `{"role": number}` table
     * over the sizes the window is laid out with, the reserved `scale` a density
     * under every role.
     */
    metrics?: Record<string, number>;
    } = {},
    ...children: GuiNode[]
): View {
    const {
        title, flow, layout, margin, gap, cols, hug, status, statusItems, plays, keys, verbs, askClose, answers,
        history, dockPage, dockEdge, dockTab, dockFold, dockStay, dockTip, dockIcon, remember, kept, document, header, closable, modified, activation, progress, progressLabel, theme, split, menu: bar, main, glyphs, metrics,
        ...rest
    } = options;
    return node("window", {
        ...rest,
        ...drop([
            ["title", title],
            ["flow", flow ?? layout],
            ["margin", margin],
            ["gap", gap],
            ["cols", cols],
            ["theme", theme],
            ["menu", bar === undefined ? undefined : [...bar]],
            ["main", main],
            ["glyphs", glyphs === undefined ? undefined : { ...glyphs }],
            ["metrics", metrics === undefined ? undefined : { ...metrics }],
            ["split", flag(split)],
            ["hug", flag(hug)],
            ["status", flag(status)],
            ["status_items", statusItems === undefined ? undefined : statusItems.map((s) => ({ ...s }))],
            ["plays", flag(plays)],
            ["keys", typeof keys === "string" ? [keys] : keys && [...keys]],
            ["verbs", verbs === undefined ? undefined : { ...verbs }],
            ["ask_close", flag(askClose)],
            ["answers", flag(answers)],
            ["history", flag(history)],
            ["dock_page", dockPage],
            ["dock_edge", dockEdge],
            ["dock_tab", flag(dockTab)],
            ["dock_fold", flag(dockFold)],
            ["dock_stay", flag(dockStay)],
            ["dock_tip", dockTip],
            ["dock_icon", dockIcon],
            ["remember", remember],
            ["kept", kept],
            ["document", document],
            ["header", header],
            ["closable", flag(closable)],
            ["modified", flag(modified)],
            ["activation", flag(activation)],
            ["progress", progress],
            ["progress_label", progressLabel],
        ]),
        children: [...(options.children ?? []), ...children],
    });
}

/**
 * The older spelling of {@link view}, kept because it is what every tree
 * written before the root rule says. One node type, one builder.
 */
export const window = view;

/**
 * Bodies superimposed on one time axis, ruler, selection and playhead.
 * `layer` names the editable body; `hidden` lists bodies excluded from drawing
 * and editing. A signal body's visual `layers` stay inside that body.
 */
export function pane(
    options: Props & { axes?: AxisPair; layer?: string; hidden?: string; children?: readonly GuiNode[] } = {},
    ...children: GuiNode[]
): View {
    return node("pane", { ...options, children: [...(options.children ?? []), ...children] });
}

/**
 * A nestable `panel` container. As a child it takes the same place props as
 * any widget; `theme` makes it a theme group over its whole subtree.
 */
export function panel(
    options: GroupOptions & {
        flow?: string;
    /**
     * Size to the content instead of to the share the layout offers: a `row`
     * adds its children up along its axis and takes the tallest across it, a
     * `col` the other way round, a `grid` counts its cells. The question
     * reaches the whole subtree, and an axis a child leaves elastic (a plane,
     * a lane, a heavy view) is one the container hands back.
     */
    hug?: boolean;
    } = {},
    ...children: GuiNode[]
): View {
    const {
        flow, layout, margin, gap, cols, hug, theme,
        title, frame, collapsed, modal, split, pack, divide, ground, ...rest
    } = options;
    return node("layout", {
        ...rest,
        ...drop([
            ["flow", flow ?? layout],
            ["margin", margin],
            ["gap", gap],
            ["cols", cols],
            ["theme", theme],
            ["hug", flag(hug)],
            ...group(title, frame, collapsed, modal, split, pack, divide, ground),
        ]),
        children: [...(options.children ?? []), ...children],
    });
}

/**
 * A `stack` container showing **one child at a time**: the one at `index`.
 *
 * The shown page fills the container (`margin` insets it); the hidden ones are
 * not laid out and not drawn, so a page costs nothing while it is away -- but
 * they stay in the tree, so a heavy view keeps its GPU slot across a switch and
 * comes back without re-uploading anything.
 *
 * `index` is live via `set`, and it is the prop a {@link param} shares with a
 * control: a toggle or a choice over the same one flips the page with no
 * round-trip through this script -- which is what makes tabs, a pager and a
 * waveform/spectrogram switch composition rather than widgets. An `index`
 * outside the children shows nothing: a blank page rather than a clamped one.
 */
export function stack(
    options: WidgetOptions & {
        /** The child shown, from 0 (the default). */
        index?: number | Param;
        /** The inset before the shown page (default 6). */
        margin?: Length;
        /** A theme group over the whole subtree, hidden pages included. */
        theme?: Record<string, string>;
        /**
         * Size to the **largest** page rather than to the shown one, so
         * flipping a pager does not resize it.
         */
        hug?: boolean;
        children?: readonly GuiNode[];
    } = {},
    ...children: GuiNode[]
): View {
    const { index, margin, hug, theme, ...rest } = options;
    return node("layout", {
        ...rest,
        flow: "stack",
        ...drop([
            ["index", index],
            ["margin", margin],
            ["hug", flag(hug)],
            ["theme", theme],
        ]),
        children: [...(options.children ?? []), ...children],
    });
}

/**
 * A `scroll` container: a 2D workspace onto a virtual content area.
 *
 * The children lay out into a content area larger than the widget, seen
 * through a window that pans and zooms -- dragging the empty plane pans it,
 * the wheel zooms anchored at the cursor. The constrained scroll views are
 * this same widget configured down: `{ axis: "y", zoom: false }` is a plain
 * vertical scroll view, `{ axis: "x", zoom: false }` a horizontal strip,
 * `{ zoom: "ctrl" }` keeps both -- the wheel scrolls (Shift scrolls x) and Ctrl
 * with the wheel zooms, a page of text or of music -- and the default is the
 * free plane. `layout` defaults to `"free"` here, so a child's
 * `x`/`y`/`w`/`h` place it in **content units**.
 */
export function scroll(
    options: ContainerOptions & {
        /** The arrangement inside the content area; `layout` is its old name. */
        flow?: string;
        /** `"both"` (the default), `"x"` or `"y"`. */
        axis?: string;
        /** The wheel zoom (on by default); `"ctrl"` makes it wait for Ctrl, the wheel scrolling. */
        zoom?: boolean | "ctrl";
        /** The content area, when the children's extents should not size it. */
        contentW?: number;
        contentH?: number;
        /**
         * The view state: the content coordinates at the widget's top-left
         * corner, and physical pixels per content unit. Live via `set`, and
         * emitted as `"view" x y zoom` when a gesture moves them.
         *
         * Omitting `viewZoom` is not the same as passing `1`: a plane with no
         * zoom of its own starts at the **display's scale**, so one content unit
         * is one logical pixel and the boxes come up the size they are meant to
         * look. Pass a number (or turn the wheel) and it is literal from then
         * on; `set({viewZoom: 0})` clears it again -- how a script says "back to
         * the default" for a number it cannot name.
         */
        viewX?: number;
        viewY?: number;
        viewZoom?: number;
        /**
         * **Scroll bars** along the axes the plane pans, each shown only where
         * the content is larger than the view: a thumb a drag moves, and a
         * groove a press on brings the thumb to.
         */
        bars?: boolean;
        /**
         * On a view that pans along one axis and flows its children: it asks
         * for as much room as they take and gives all of it back, so it
         * scrolls only where its container is short of it, as the fields of a
         * dialog do in a small window.
         */
        hug?: boolean;
    } = {},
    ...children: GuiNode[]
): View {
    const {
        axis, zoom, contentW, contentH, viewX, viewY, viewZoom, bars, hug,
        flow, layout, margin, gap, cols, theme, ...rest
    } = options;
    return node("plane", {
        ...rest,
        ...drop([
            ["axis", axis],
            ["zoom", zoom === "ctrl" ? zoom : flag(zoom)],
            ["content_w", contentW],
            ["content_h", contentH],
            ["view_x", viewX],
            ["view_y", viewY],
            ["view_zoom", viewZoom],
            ["flow", flow ?? layout],
            ["margin", margin],
            ["gap", gap],
            ["cols", cols],
            ["theme", theme],
            ["bars", flag(bars)],
            ["hug", flag(hug)],
        ]),
        children: [...(options.children ?? []), ...children],
    });
}

// ---- the light controls ----

/**
 * Static `label` text. `textSize` is a text role of the host's sizes
 * (`"caption_scale"`; without one it is `"text_scale"`, so a density or a
 * theme resizes the text) or a number, the glyph scale over the host's font --
 * every text-bearing widget takes it; a host drawing with its embedded 5x7 face quantizes it to half-steps, one built with a rasterizer
 * takes it as sent. `wrap` word-
 * wraps to the label's width (off, an overflowing line clips with an
 * ellipsis); `align` places each line: `"start"` (the default), `"center"` or
 * `"end"`.
 *
 * `live: true` makes the text a **reading** -- a clock, a counter, something
 * a script sets many times a second. The host then draws it over the window's
 * kept picture, so a `set` of its text redraws the label and not the window.
 * A live label sizes nothing: give it a `w`, a `weight` or a `widest`, since a container
 * fitted to its content does not follow it.
 *
 * `variant` says what the label is, as the design system's: `"text"` (the
 * default), `"caption"` (a field's caption over it, in the medium weight and
 * flush with the field), `"help"` (the sentence under a field, smaller and
 * quiet), `"badge"` (a small pill on the secondary fill), `"path"` (a
 * value read and not typed, such as a folder: a field's box on the muted
 * fill, in the code face) or `"code"` (a path or a command in a line of a
 * list: the code face, small and quiet).
 */
export function label(
    text = "",
    options: WidgetOptions & {
        textSize?: TextSize;
        wrap?: boolean;
        align?: string;
        live?: boolean;
        /**
         * A dot before the text in a role of the theme -- a state: `"success"`,
         * `"warning"` or `"destructive"`.
         */
        dot?: string;
        /** The text in the dimmed role, as a status line's is. */
        muted?: boolean;
        variant?: "text" | "caption" | "help" | "badge" | "path" | "code";
        /**
         * With `shows`, the id of the {@link timeruler}, or of any view with a
         * time axis, that is read in place of the text.
         */
        ruler?: number;
        /**
         * What is read of the `ruler`'s axis at its play cursor: `"tempo"`
         * (`120 BPM`) or `"meter"` (`4/4`, from the axis' `meter_map`). The host
         * keeps it current; it is a live label, so it takes a `w`.
         */
        shows?: "tempo" | "meter";
        /**
         * The widest text the label will show (`"-60.0 dB"`): it keeps that
         * room whatever it says, and is drawn in the figures of one width, so
         * a number that changes neither moves nor pushes what is beside it.
         */
        widest?: string;
    } = {},
): View {
    const { textSize, wrap, align, live, dot, muted, variant, ...rest } = options;
    return node("label", {
        ...rest,
        text,
        ...drop([
            ["text_size", textSize],
            ["wrap", flag(wrap)],
            ["align", align],
            ["live", flag(live)],
            ["dot", dot],
            ["muted", flag(muted)],
            ["variant", variant],
        ]),
    });
}

/** The options the continuous controls share: a range, a value and a label. */
export interface RangeOptions extends WidgetOptions {
    label?: string;
    min?: number;
    max?: number;
    /**
     * The bend of the range the handle travels: `0` (the default) is linear,
     * negative spends most of the range on the first half of the travel and
     * positive on the last half -- the fine-at-the-bottom feel a frequency or
     * an amplitude control wants. The same bend `lincurve` runs, read by the
     * host out of the shared core.
     */
    curve?: number;
    /**
     * `"exp"` travels by **ratios** instead -- halfway between 20 and 20000 is
     * 632, what a frequency or a time wants -- over a positive range, and wins
     * over `curve`. `"fader"` makes it a **fader** over a gain from 0 up to
     * `max`: a decibel takes the same travel around unity and less towards the
     * foot, which is silence, and the value is read and typed in decibels
     * while it stays a gain in what it sends.
     */
    warp?: "linear" | "exp" | "fader";
    /**
     * The grid a **drag** lands on, in the value's own units: `1` over
     * `0..127` is the integers a MIDI note number wants, and a FaustDef's
     * parameter arrives with the one its `hslider` declared. Counted from
     * `min` and never past `max`: a grid that does not divide the range
     * (`0..10` by `3`) stops on the last whole step, `9`, rather than on an
     * off-grid `10`, and a reversed range (`min > max`) steps from its own
     * `min` downward. A value *you* send is drawn as sent -- the step is a rule
     * about the hand, not a constraint on the document.
     */
    step?: number;
    value?: number | Param;
    /**
     * The value a **double click** puts back -- a fader's unity, a pan's
     * centre -- reported as any change is; built from a def's control, it is
     * the control's default. Without one, a double click is a press.
     */
    default?: number;
    /**
     * Written after the value wherever the control says it, a unit: `"x"`
     * makes a speed read `1.25x`. A figure typed may leave it out.
     */
    suffix?: string;
    textSize?: TextSize;
}

function rangeProps(options: RangeOptions): [Props, Props] {
    const {
        label: text,
        min,
        max,
        curve,
        warp,
        step,
        value,
        default: reset,
        suffix,
        textSize,
        ...rest
    } = options;
    return [
        rest,
        drop([
            ["label", text],
            ["min", min],
            ["max", max],
            ["curve", curve],
            ["warp", warp],
            ["step", step],
            ["suffix", suffix],
            ["value", value],
            ["default", reset],
            ["text_size", textSize],
        ]),
    ];
}


/**
 * Anything a control widget can be built from: the graph's own `Control`
 * object, or the `ControlInfo` every def family answers with
 * (`sd.control("freq")`, `fd.control("cutoff")`, `gd.control("mix")`).
 */
export interface ControlLike {
    name: string;
    default: number;
    /**
     * A `ControlInfo`'s range, where its def declares one -- read
     * structurally, because on a graph `Control` `min`/`max` are the binary
     * operators and naming the fields here would collide with them.
     */
    range?: [number, number] | null;
    /** What a graph `Control` said about how it is drawn. */
    display?: { min?: number; max?: number; step?: number; warp?: string };
    step?: number | null;
    /** A `ControlInfo`'s warp, where its def declares one. */
    warp?: string;
    /**
     * The control type the def declared (`"kr"`, `"tr"`, `"ir"`), which
     * {@link button} reads: only a trigger returns to zero on its own, so only
     * a trigger can be driven by a button that sends nothing on release.
     */
    rate?: string | null;
}

/**
 * Whether `x` is a control rather than an option bag.
 *
 * Both carry a `name` -- a control's is the one the server addresses, an option
 * bag's is the handle index -- so the tell is `default`, which every control has
 * (a `Control` object and a `ControlInfo` alike) and no widget option is. In
 * Python the two are told apart by position, one positional and the rest
 * keywords; TypeScript has one positional slot, so it reads the shape.
 */
function isControl(x: unknown): x is ControlLike {
    return x !== null && typeof x === "object"
        && typeof (x as ControlLike).name === "string"
        && typeof (x as ControlLike).default === "number";
}

/**
 * A control's own props for a widget built from it: its name and its default as
 * the value -- plus how it is drawn, where the control says.
 *
 * The **entry point named once**, for what a def actually knows: what the
 * control is called (which is what `/node_set` addresses) and what it starts at.
 *
 * **The range is the control's when it declares one** -- a FaustDef's slider
 * brings it, a SynthDef's control may say it (`control("freq", 440, { min: 20,
 * max: 20000, warp: "exp" })`) -- and the widget's otherwise:
 * `knob(freq, { min: 110.0, max: 880.0 })`. A widget that needs a range and
 * has none is refused rather than guessed at; the guessing is the generic node
 * editor's (`edit` of a node), which draws every control of a def and has to.
 *
 * Explicit options win: the control says what it is, the call says how to draw
 * it. That includes `name`, which is the handle's index -- the two are usually
 * the same string and need not be.
 *
 * A {@link param} stands in the control's place: the widget is a view of it,
 * and what the call does not say is the parameter's, which the host reads
 * there.
 *
 * @internal
 */
export function _fromControl(
    control: ControlLike | Param,
    given: Props,
    { needsRange }: { needsRange: boolean },
): Props {
    if (control instanceof Param) return { value: control, ...given };
    let lo: number | undefined;
    let hi: number | undefined;
    let step: number | undefined;
    let warp: string | undefined;
    if (control.display !== undefined) {
        // a graph's control: what it said about its drawing, if anything
        ({ min: lo, max: hi, step, warp } = control.display);
    } else {
        // a ControlInfo, whichever family reported it. Only a number counts:
        // on a graph `Control` `min`/`max` are the binary operators.
        const info = control as { min?: unknown; max?: unknown };
        [lo, hi] = control.range
            ?? (typeof info.min === "number" ? [info.min, info.max as number] : [undefined, undefined]);
        step = control.step ?? undefined;
        warp = control.warp;
    }
    if (needsRange && lo === undefined && given.min === undefined) {
        throw new Error(
            `control '${control.name}' has no range to be drawn over -- spell one ` +
                `on the widget (knob(${control.name}, { min: ..., max: ... })) or ` +
                `declare it on the control (control("${control.name}", ..., { min: ..., max: ... }))`,
        );
    }
    const own = drop([
        ["name", control.name],
        ["label", control.name],
        ["value", control.default],
        ["default", control.default],
        ["min", lo],
        ["max", hi],
        ["step", step],
        ["warp", warp],
    ]);
    for (const [key, value] of Object.entries(given)) {
        if (value !== undefined) own[key] = value;
    }
    return own;
}

/**
 * Splits a control widget's arguments: `knob(freq, { ... })` or `knob({ ... })`.
 * Returns the control (or `null`) and the option bag.
 */
function controlArgs<T>(
    first: ControlLike | Param | T | undefined,
    second: T | undefined,
): [ControlLike | Param | null, T] {
    if (first instanceof Param || (first !== undefined && isControl(first))) {
        return [first, (second ?? {}) as T];
    }
    return [null, ((first ?? second ?? {}) as T)];
}

/** A `knob`'s options: a range's, and how large it is. */
export interface KnobOptions extends RangeOptions {
    /**
     * `"sm"` (a strip's pan) or `"xs"` (a send's level) makes it a **dial in a
     * line of controls**: a disc one line tall, in the theme's neutral `dial`,
     * with its value written beside it and no label drawn. The default is the
     * knob of a panel.
     */
    size?: "default" | "sm" | "xs";
    /** `false` writes no value; a dial's tip says it after the label. */
    readout?: boolean;
}

/**
 * A rotary `knob` over a continuous range.
 *
 * Takes a def's control first -- `knob(freq)`, `knob(sd.control("freq"))` -- and
 * reads its **name** and its **default** off it, so the widget and the graph
 * cannot disagree about what `"freq"` is. The **range is the widget's**:
 * `knob(freq, { min: 110.0, max: 880.0 })`. Only a Faust parameter arrives with
 * one, and an option still wins over it.
 */
export function knob(control?: ControlLike | Param | KnobOptions, options?: KnobOptions): View {
    const [source_, opts] = controlArgs<KnobOptions>(control, options);
    const { size, readout, ...plain } = opts;
    const [rest, props] = rangeProps(plain);
    // `rest` last: the control says what it is, the call says how to draw it,
    // and `name` is the one key both carry (the handle's index against the
    // control's own).
    const built = source_ === null
        ? { ...rest, ...props }
        : { ..._fromControl(source_, props, { needsRange: true }), ...rest };
    return node("knob", { ...built, ...drop([["size", size], ["readout", readout]]) })
        .setControl(source_);
}

/** A `slider`'s options: a range's, and how it is laid out. */
export interface SliderOptions extends RangeOptions {
    /** Along the y axis, min at the bottom, instead of horizontally. */
    vertical?: boolean;
    /**
     * Stands a scale beside the groove, `"left"` or `"right"` of a vertical
     * slider and `"top"` or `"bottom"` of a horizontal one: a fader's levels
     * in decibels, or the values of a plain range.
     */
    ruler?: "left" | "right" | "top" | "bottom" | "off";
    /** `false` draws no value under the groove. */
    readout?: boolean;
}

/**
 * A continuous `slider`. `vertical` lays it out along the y axis (min at the
 * bottom) instead of horizontally. A vertical fader (`warp: "fader"`) is drawn
 * with a cap, in the theme's neutral `cap`, and with no `ruler` it marks its
 * levels beside the groove, unity the longest.
 *
 * Takes a def's control first, like {@link knob}.
 */
export function slider(
    control?: ControlLike | Param | SliderOptions,
    options?: SliderOptions,
): View {
    const [source_, opts] = controlArgs<SliderOptions>(control, options);
    const { vertical, ruler, readout, ...plain } = opts;
    const [rest, props] = rangeProps(plain);
    const built = source_ === null
        ? { ...rest, ...props }
        : { ..._fromControl(source_, props, { needsRange: true }), ...rest };
    // Only a vertical slider says so: the host reads the prop's absence as
    // horizontal, and the Python builder emits nothing for a false one.
    return node("slider", {
        ...built, ...drop([
            ["vertical", vertical || undefined], ["ruler", ruler], ["readout", readout],
        ]),
    }).setControl(source_);
}

/** A `number`'s options: a range's, and the arrows that step it. */
export interface NumberOptions extends RangeOptions {
    /**
     * Puts the `label` beside the field, at its left, in a column that wide: a
     * length, a size role (`"caption_w"`) so that the fields of a form line
     * up, or `"fit"` for the caption's own width. Without one, or at `0`, it
     * stands over the field.
     */
    labelW?: Length;
    /**
     * A pair of arrows at the field's right edge that move the value one
     * `step` each -- the same step the arrow keys take when the field holds the
     * focus.
     */
    stepper?: boolean;
    /**
     * Takes a figure typed as it is, where without it the figure goes to the
     * nearest `step`.
     */
    exact?: boolean;
    /**
     * **Makes it a time**: the id of a {@link timeruler}, or of any view with a
     * time axis, whose unit, tempo and bars it is written in -- `3:2.500`,
     * `1:02.500`, a sample count, a timecode -- and follows as they change. Its
     * value is **seconds** whatever the unit, from `min` (0) with no upper end
     * unless `max` gives one. Each part of it (the bar, the beat, the
     * milliseconds) is clicked, typed, dragged and turned with the wheel by
     * itself; with none in hand what is typed is the whole time. `step` is then
     * the arrows' in clock time.
     */
    ruler?: number;
    /**
     * Where a time that is a **length** begins, in seconds: its bars and beats
     * depend on it under a tempo that changes. A length is counted from zero, a
     * place from one.
     */
    start?: number;
    /** Where a time that is a length ends, in seconds, in place of `start`. */
    end?: number;
    /**
     * Makes it **a mark of the `ruler`'s axis** and not a value of its own:
     * `"playhead"` the clock (the play cursor while it runs, else the position
     * cursor), `"sel_start"`, `"sel_end"` and `"sel_len"` the selection's edges
     * and length. The host keeps it where the mark stands, and a time typed
     * into it moves the mark, told by the **ruler** as a hand on it is: its
     * `"locate"` or its `"selection"`, never a value of the field's.
     */
    shows?: "playhead" | "sel_start" | "sel_end" | "sel_len";
    /**
     * Makes the value **how far several things are moved**, for a field over
     * things that do not share one: it is shown with its sign, `+0` for none,
     * over a range that goes both ways, and a time that is one is a length
     * counted from `start` or `end` on the side it goes to (`+1:0.000`, a bar
     * later).
     */
    change?: boolean;
    /**
     * Shows **no value** (`--`), for a field over things that have several:
     * there is nothing to step or drag, and the figure typed is reported and
     * shown from there on.
     */
    mixed?: boolean;
}

/**
 * A draggable numeric read-out over a range. Takes a control, like
 * {@link knob}. A vertical drag moves it one `step` a pixel (a thousandth of
 * the range without one), ten with Shift and a tenth with Alt.
 *
 * With `ruler` it is a **time**, in seconds, written as that ruler counts:
 *
 * ```ts
 * view(timeruler({ id: 1, ruler: "beats", sampleRate: sr, tempo: 2.0 }),
 *      number({ name: "at", ruler: 1, value: 4.75 }),                 // 3:2.500
 *      number({ name: "length", ruler: 1, value: 2.0, start: 4.75 })) // 1:0.000
 * ```
 */
export function number(
    control?: ControlLike | Param | NumberOptions,
    options?: NumberOptions,
): View {
    const [source_, all] = controlArgs<NumberOptions>(control, options);
    const { labelW, stepper, change, mixed, exact, ...opts } = all;
    const [rest, ranged] = rangeProps(opts);
    const props = {
        ...ranged,
        ...drop([
            ["label_w", labelW],
            ["stepper", flag(stepper)],
            ["change", flag(change)],
            ["mixed", flag(mixed)],
            ["exact", flag(exact)],
        ]),
    };
    const built = source_ === null
        ? { ...rest, ...props }
        : { ..._fromControl(source_, props, { needsRange: true }), ...rest };
    return node("number", built).setControl(source_);
}

/**
 * A `button`'s options: which primitive reaches the server, and the two values
 * it sends.
 */
export interface ButtonOptions extends WidgetOptions {
    label?: string;
    /**
     * Which pointer primitive reaches the server: `"gate"` (the default) sends
     * `on` at the press and `off` at the release, `"press"` sends `on` and
     * nothing after it.
     */
    mode?: "gate" | "press";
    /** What the press sends, and what the release sends under `"gate"`. */
    on?: number;
    off?: number;
    /**
     * Drawn before the label, or in its place when there is none: the name of
     * an icon the host carries (a Lucide name: `"play"`, `"eraser"`,
     * `"chevron-right"`; the widget protocol lists them), or else one
     * character, a glyph ({@link ICON} names the ones the host's own face
     * draws).
     */
    icon?: string;
    /** No box until the pointer is over the button -- what a row of tools wants; like a tool, it takes no focus. */
    flat?: boolean;
    /**
     * A {@link menu} tree: the button then opens it under itself instead of
     * firing, and what it reports is the entry picked, as `"menu" verb`.
     */
    menu?: MenuTree;
    /**
     * The button is a **tool**: a click performs this verb as the key bound
     * to it would -- `"cut"`, `"play"`, `"select_all"` -- on what the
     * window's focus is on, or on the view the window names as its `main`,
     * and the window's owner hears it where the host performs no such verb. A
     * tool reports nothing of its own and takes no focus.
     */
    verb?: string;
    /**
     * Marks the **default action** of the dialog the button is in: the keys
     * go to it as the dialog comes up, when the dialog has no field to give
     * them to, and Enter in one of the dialog's single-line fields presses
     * it, as a form submits.
     */
    default?: boolean;
    /**
     * What the button is for, as the design system's: `"default"` (the
     * primary fill: what a form is for), `"outline"` (an edge and a shadow,
     * what a button naming none is), `"secondary"` (the quiet fill, the
     * panel's own ground), `"ghost"` (no fill until the
     * pointer is over it, as `flat`), `"destructive"` or `"link"`.
     */
    variant?: "default" | "outline" | "secondary" | "ghost" | "destructive" | "link";
    /** Its height: `"default"`, `"sm"`, `"xs"` or `"lg"`; an icon alone makes it square. */
    size?: "default" | "sm" | "xs" | "lg";
    /**
     * The keys that press it while the dialog it is in is up (`"Ctrl+L"`),
     * whichever of the dialog's widgets has the keys: a dialog's own keys,
     * since the window's are behind it. A chord the field being typed in
     * edits with (`Ctrl+A`) stays the field's.
     */
    chord?: string;
    textSize?: TextSize;
}

/**
 * A push `button`, whose **press is the event**.
 *
 * `mode` says which of the two pointer primitives reaches the server:
 *
 * - `"gate"` (the default) sends `on` at the press and `off` when the button is
 *   let go, so the value lasts exactly as long as the button is held -- what an
 *   envelope's gate reads, and what a trigger control ignores the tail of by
 *   definition.
 * - `"press"` sends `on` at the press and nothing after it: the bang.
 *
 * Takes a def's control first, like {@link knob} -- a gate needs no range, so
 * none is required here:
 *
 * ```ts
 * button(gate, { label: "hold" });               // 1 while held, 0 on release
 * button(trig, { mode: "press", label: "fire" }); // one message, the bang
 * ```
 *
 * **A widget cannot make a value instantaneous**: what is sent is held by
 * whoever receives it. So `mode: "press"` against a def's control is only a
 * bang where the control returns to zero on its own -- a `rate: "tr"`, which the
 * server resets after one block -- and building it over any other control
 * throws, since it would leave `on` standing forever. A button that drives no
 * control has no such trouble: it emits a `/gui_event` and one message *is* an
 * event.
 *
 * `on`/`off` are the two values it sends (`1`/`0` by default). Press and
 * release are the primitives, and a **click** -- a press and a release that
 * landed inside -- is a composed gesture rather than a mode.
 */
export function button(
    control?: ControlLike | Param | ButtonOptions,
    options?: ButtonOptions,
): View {
    const [source_, opts] = controlArgs<ButtonOptions>(control, options);
    if (source_ instanceof Param) {
        throw new TypeError("a button holds no value, so it is no view of a parameter");
    }
    const {
        label: text, mode, on, off, icon, flat, menu: list, verb, default: isDefault, variant,
        size, chord, textSize, ...rest
    } = opts;
    if (mode !== undefined && mode !== "gate" && mode !== "press") {
        throw new Error(
            `unknown button mode '${mode}'; use "gate" (on while held) or ` +
                '"press" (one message, the bang)',
        );
    }
    const props = drop([
        ["label", text], ["mode", mode], ["on", on], ["off", off],
        ["icon", icon], ["menu", list === undefined ? undefined : [...list]], ["verb", verb],
        ["text_size", textSize], ["flat", flag(flat)], ["default", flag(isDefault)],
        ["variant", variant], ["size", size], ["chord", chord],
    ]);
    let built;
    if (source_ === null) {
        built = { ...rest, ...props };
    } else {
        if (mode === "press" && source_.rate !== "tr" && source_.rate !== "trigger") {
            throw new Error(
                `button(mode: "press") drives '${source_.name}', which holds what it ` +
                    "is sent: the press would leave it at `on` forever. Declare the " +
                    'control a trigger (rate: "tr"), which the server resets after one ' +
                    "block, or use the default gate mode",
            );
        }
        // A button holds no value between presses, so the control's default has
        // nothing to seed here: `on`/`off` are what it sends, and its own name
        // is what the binding addresses.
        const { min: _min, max: _max, step: _step, value: _value, ...own } =
            _fromControl(source_, props, { needsRange: false });
        built = { ...own, ...rest };
    }
    return node("button", built).setControl(source_);
}

/** A `toggle`'s options: its state, and the two values that state stands for. */
export interface ToggleOptions extends WidgetOptions {
    label?: string;
    /** The state the box is drawn in. */
    value?: boolean | Param;
    /** The two values that state stands for on the wire. */
    on?: number;
    off?: number;
    /**
     * The picture, over the same state: `"check"` (the default, a box that is
     * filled or empty), `"switch"` (a track with a knob at one end or the
     * other) or `"button"` (a button that stays pressed).
     */
    view?: "check" | "switch" | "button";
    /** An icon's name or one character drawn with the label, as on {@link button}. */
    icon?: string;
    /**
     * `"outline"` stands the button view in a box with an edge while it is
     * off, where the default has neither.
     */
    variant?: "default" | "outline";
    /**
     * What an outlined button is filled with while it is on, a role of the
     * theme or a `"#rrggbb"`: a mixer's mute and solo.
     */
    lit?: string;
    /**
     * How strong a border in the `lit` color an outlined button has, on or
     * off, from `0` (none, the default) to `1`: there is something behind it.
     */
    ring?: number;
    textSize?: TextSize;
}

/**
 * A boolean `toggle`. `value` is its state; what it *sends* is `on` or `off`,
 * `1`/`0` by default (OSC has no bool).
 *
 * The state is a boolean; **the two values it stands for need not be**. A
 * bypass lives at `0.0`/`0.7` and a mode at `1`/`2`, and neither is a span a
 * widget could be drawn over -- which is why they are a pair and not a
 * `min`/`max`:
 *
 * ```ts
 * toggle(bypass, { on: 0.7, off: 0.0, label: "wet" });
 * ```
 */
export function toggle(
    control?: ControlLike | Param | ToggleOptions,
    options?: ToggleOptions,
): View {
    const [source_, opts] = controlArgs<ToggleOptions>(control, options);
    const {
        label: text, value, on, off, view: look, icon, variant, lit, ring, textSize, ...rest
    } = opts;
    if (look !== undefined && !["check", "switch", "button"].includes(look)) {
        throw new Error(
            `unknown toggle view '${String(look)}'; use "check", "switch" or "button"`,
        );
    }
    if (variant !== undefined && !["default", "outline"].includes(variant)) {
        throw new Error(
            `unknown toggle variant '${String(variant)}'; use "default" or "outline"`,
        );
    }
    const props = drop([
        ["label", text], ["on", on], ["off", off], ["view", look], ["icon", icon],
        ["variant", variant], ["lit", lit], ["ring", ring],
        ["text_size", textSize], ["value", value instanceof Param ? value : flag(value)],
    ]);
    // A toggle needs no range: it is 0/1 whatever the control declares.
    const built = source_ === null
        ? { ...rest, ...props }
        : { ..._fromControl(source_, props, { needsRange: false }), ...rest };
    return node("toggle", built).setControl(source_);
}

/**
 * An editable `text` field. The entered string is emitted on **every** edit --
 * like a slider's value, never gated on Enter. `multiline` allows embedded
 * newlines and a growing field; `value` seeds the contents (and sets them
 * live). `invalid` says what it holds is refused: its edge is drawn in the
 * destructive role until it is set off.
 */
export function text(
    options: WidgetOptions & {
        value?: string | Param;
        label?: string;
        /**
         * Puts the `label` beside the field, at its left, in a column that wide: a
         * length, a size role (`"caption_w"`) so that the fields of a form line
         * up, or `"fit"` for the caption's own width. Without one, or at `0`, it
         * stands over the field.
         */
        labelW?: Length;
        multiline?: boolean;
        /** How many lines tall a multiline field is. */
        lines?: number;
        invalid?: boolean;
        /** What the field shows, quieter, while it holds nothing. */
        placeholder?: string;
        /**
         * What is selected, `[start, end]` in characters, or one offset for the
         * caret alone: a field opening with a name selects what is typed over
         * (`select: [0, 4]` over `"take.wav"`). Set live, it is carried out
         * once and kept nowhere, as a key is.
         */
        select?: readonly [number, number] | number;
        textSize?: TextSize;
    } = {},
): View {
    const {
        value, label: name, labelW, multiline, lines, invalid, placeholder, select, textSize,
        ...rest
    } = options;
    return node("text", {
        ...rest,
        ...drop([
            ["value", value],
            ["label", name],
            ["label_w", labelW],
            ["lines", lines],
            // A true boolean here, as on a slider's `vertical`: the host reads
            // both forms, and these two props have always ridden as bools.
            ["multiline", multiline],
            ["invalid", flag(invalid)],
            ["placeholder", placeholder],
            ["select", typeof select === "number" || select === undefined ? select : [...select]],
            ["text_size", textSize],
        ]),
    });
}

/**
 * One row of a {@link table}: its cells, and -- in a tree -- how deep it is
 * and, for a **branch**, whether the rows under it are shown. `dim` draws it
 * in the dim ink: a row that is there and not in force. `check` puts a check
 * before its first cell, on or off, and `color` (`"#rrggbb"` or a theme role) a swatch. A
 * plain list of its cells says the same thing for a row with none of them.
 */
export function row(
    cells: readonly (string | number)[],
    options: { depth?: number; open?: boolean; dim?: boolean; check?: boolean; color?: string } = {},
): Record<string, unknown> {
    const out: Record<string, unknown> = { cells: cells.map(String) };
    if (options.depth !== undefined) out.depth = options.depth;
    if (options.open !== undefined) out.open = options.open;
    if (options.dim !== undefined) out.dim = options.dim;
    if (options.check !== undefined) out.check = options.check;
    if (options.color !== undefined) out.color = options.color;
    return out;
}

/**
 * What a {@link table}'s rows give when they are dragged: a carry of `kind`,
 * one item per row (the row's index where there are none), shown by `icon`
 * and the cell of column `name`.
 */
export interface CarrySpec {
    kind: string;
    items?: readonly unknown[];
    icon?: string;
    name?: number;
}

/**
 * A column of a {@link table}: its title, or a title and a fixed width -- a
 * length, a size role, or `"fit"` for its title's and its widest cell's.
 */
export type ColumnSpec = string | { title: string; w?: Length };

/**
 * Rows of data: a `table`, which is also a list and a tree.
 *
 * `rows` is a list of rows, each a list of its cells or a {@link row};
 * `columns` names the columns (a title, or `{ title, w }` for one of a fixed
 * width -- a length, a size role, or `"fit"` for its title's and its widest
 * cell's -- and the others share what is left), and a list with none is one
 * column with no header. A row with a `depth` sits under the row above it that is
 * less deep, and one with `open` is a **branch** that folds the rows under it.
 * Only the rows on screen are drawn, and the wheel scrolls the rest. The rows
 * travel with every `set` of them, which the host takes inside a frame up to
 * fifty thousand; a longer list is one to page -- hold it here and send the
 * stretch a reader is in.
 *
 * It reports what a hand did, in the owner's terms: `"select" i ...` with the
 * indices now selected (Ctrl adds, Shift ranges, when `multiple`);
 * `"activate" i` on a double click or Enter; `"open" i 1|0` when a branch
 * folds or unfolds and `"check" i 1|0` when a row's check is pressed, each
 * drawn at once; and `"sort" column "up"|"down"` when a header is pressed of
 * a table given `sort` (`[column, "up"|"down"]`, or `[]` for no order yet).
 * **Ordering the rows is yours** -- the host moves the mark and asks; send the
 * rows back in the new order; without `sort` the headers are titles and a
 * press on one does nothing. With the focus, the
 * arrows walk the rows, Left and Right fold and unfold, Enter activates, and
 * a name typed selects the first row whose cell in the first titled column
 * starts with it; with `typeAhead` off a letter is left to the window's shortcuts.
 *
 * A table is as tall as the room it is given; with `fit` it is as tall as its
 * rows, for a few fields listed in a column, and with `lines` as tall as that
 * many rows under its header, whatever it holds (with both, at least that
 * many). With `carry` --
 * `{ kind, items, icon, name }` -- its rows are dragged out of it as a carry
 * of that kind, holding the selected rows' items, to whatever element takes
 * it (a `multitrack` takes `"sources"`). With `drops`, a kind of carry, its
 * rows take one between them, their own to be put in order: the gap is marked,
 * and let go it reports `"dropped" kind items { row }`, the row it lands
 * before (as many as there are for after the last).
 *
 * Its secondary button opens `itemMenu` over a row, which it selects first
 * unless it is already selected, and `listMenu` over the header or the space
 * under the rows, which leaves the selection as it is: each a menu of the
 * window's verbs, as a `menubar`'s. With neither it opens nothing.
 *
 * With `deletes`, Delete with the focus on the table is about the rows
 * selected and not about what else the window holds: it reports
 * `"delete" i ...`, and removing them is yours.
 *
 * `shows: "markers"` with `ruler`, the id of a {@link timeruler} or of any
 * view with a ruler, makes it **the list of that ruler's markers**: the
 * number, the name and the time of each, in the ruler's unit, with no `rows`
 * of yours. A click puts the position cursor at a marker; a double click or
 * F2 types over its name or its time, and Delete removes the ones chosen. The
 * ruler reports each as the same edit on its strip, `"markers" ...` or
 * `"locate" at`, and the list reports nothing.
 */
export function table(
    options: WidgetOptions & {
        rows?: readonly unknown[];
        columns?: readonly ColumnSpec[];
        selected?: readonly number[];
        multiple?: boolean;
        sort?: readonly [number, "up" | "down"] | readonly [];
        label?: string;
        textSize?: TextSize;
        fit?: boolean;
        lines?: number;
        carry?: CarrySpec;
        drops?: string;
        typeAhead?: boolean;
        ruler?: number;
        shows?: "markers";
        itemMenu?: readonly unknown[];
        listMenu?: readonly unknown[];
        deletes?: boolean;
    } = {},
): View {
    const { rows, columns, selected, multiple, sort, label: text, textSize, fit, carry, typeAhead, itemMenu, listMenu, deletes, ...rest } = options;
    return node("table", {
        ...rest,
        ...drop([
            ["rows", rows === undefined ? undefined : [...rows]],
            ["columns", columns === undefined ? undefined : [...columns]],
            ["selected", selected === undefined ? undefined : [...selected]],
            ["sort", sort === undefined ? undefined : [...sort]],
            ["label", text],
            ["text_size", textSize],
            ["multiple", flag(multiple)],
            ["fit", flag(fit)],
            ["carry", carry],
            ["type_ahead", flag(typeAhead)],
            ["item_menu", itemMenu],
            ["list_menu", listMenu],
            ["deletes", flag(deletes)],
        ]),
    });
}

/** Something the owner of a {@link files} chooser does to a file. */
export interface FileAction {
    /** What its menu's entry says. */
    label: string;
    /** The name it is reported by; none for an entry that opens a submenu. */
    name?: string;
    /** The extensions it is for; none, every file. */
    filter?: readonly string[];
    /**
     * A submenu of more of them, in place of a name: left out where none of
     * its own is offered on the file.
     */
    menu?: readonly FileAction[];
}

/**
 * A **file chooser**: the entries of directory `path`, drawn by the host.
 *
 * The host lists the directory itself -- the disk when it is a window, the
 * page's own storage when it is a tab, where a path is a path in that storage
 * and `/` its root -- so the same tree chooses a file in both. `filter` is the
 * extensions a file must have to be listed (`["wav", "f32"]`).
 *
 * Its **value** is the path of the file selected, so a `text` field bound to it
 * follows the selection, and `"select" ...paths` reports the files selected
 * whether or not the value is bound, with `"entry" ...paths`, the entry
 * selected last, a file or a directory (empty for none), then the others
 * selected. A double click or Enter on a file reports
 * `"pick" path`, and on a directory goes into it, reported as
 * `"path" directory`; the `..` row goes up (`parent: false` leaves it out,
 * for an owner with a control of its own that goes up).
 * With `multiple` it selects as a file explorer does: Ctrl (Command on a
 * Mac) adds or takes away an entry, Shift selects a range, Ctrl+A selects
 * every entry, and a press on an entry of a selection of several keeps it for
 * a drag, and a drag from no entry sweeps a marquee that selects the entries
 * it crosses (with Ctrl, adding them); `"pick" ...paths` accepts the files
 * selected, directories excluded. The value remains the last path. Without
 * it a press on no entry selects none.
 *
 * Its columns are the name, the size and the date each entry was last
 * changed, in local time. A press on a header orders the entries by it,
 * directories first, and reports `"sort" column "up"|"down"`; `sort`
 * (`[column, "up"|"down"]`, the columns counted from the name) sets the
 * order. The hidden entries are left out unless `showHidden`, and a name
 * typed over the rows selects the entry it starts.
 *
 * **It changes the storage it lists**, with the `tools` its owner enables,
 * none by default: `"new_file"`, `"new_folder"`, `"cut"`, `"copy"`,
 * `"paste"`, `"rename"` and `"delete"`, and in a page `"upload"`,
 * `"upload_folder"` and `"download"`. A delete is asked of the owner: picked
 * in the chooser's menu, or by the window's delete key while it has the
 * focus, it reports `"delete" ...paths`, every entry selected, and does
 * nothing, for the owner to ask the reader once and then set `change`.
 * Setting `tool` to one of the others uses it on what is selected, F2
 * renames (one entry), and the window's cut, copy and paste are the tools
 * while it has the focus. A cut or a copy holds the entries selected and a
 * paste puts them in the folder selected (or the one the file selected is
 * in), moved or copied. An entry, a file or a folder, is dragged with the
 * selection it is in as a carry of kind `"files"`, its name beside the
 * pointer, which another element may take; where `"cut"` is enabled the
 * chooser takes its own onto a folder, to move them there, and where `"paste"` is enabled it takes
 * files from outside its folder (the desktop's among them) onto a folder, to
 * copy each there. Nothing is
 * written over: a move to a name taken is refused, a copy beside its original
 * takes a name of its own, and a folder never goes into itself. The name of a
 * new file or folder is typed in a row of its own and a rename over the
 * entry, while the chooser has the focus
 * (`focus: 1`): Enter gives the name, Escape gives it up, and one that cannot
 * be given reports `"refused" tool why`, and `"unrefused" tool` once it is
 * typed again. An owner that has the paths sets `change` to one change, or a
 * list of them carried out one after the other: `{ op: "make_folder", path }`, `{ op: "make_file", path }` (an empty
 * file), `{ op: "rename", path, to }` (a rename, or a move into another
 * folder), `{ op: "copy", path, to }` (a file or a folder whole) or
 * `{ op: "remove", path }`, which moves a file or a folder of the disk to the
 * desktop's trash, or leaves it where it is when it cannot go there (a page
 * has no trash: a file or a folder of its storage goes for good, with what it
 * holds) -- and
 * in a page `{ op: "upload", path: folder }`, `{ op: "upload_folder", path: folder }`
 * or `{ op: "download", path }`, the copies to and from the disk (a folder is
 * downloaded as a zip of it, and an upload takes the place of no file that is
 * there) -- has the host carry it out once; the chooser then reports `"changed" why`, `why`
 * empty when it went well, and lists its folder again, the entries made,
 * moved or copied selected and the folder they went into open, reports a rename or a
 * move as `"renamed" path to` too, and a file made as `"made" path`, for its
 * owner to open. In a page
 * it also says how much of the page's storage is used.
 *
 * With `tree` its folders **open in place** under the one it is on, the names
 * its one column: a folder is opened and closed by its mark, a double click or
 * the arrows, and a new file or folder is made in the folder selected. Setting `refresh`
 * lists again what is shown, what is open and selected kept, and so does its
 * window coming to the front.
 *
 * `actions` are what else its owner does to a file, each a
 * `{ label, name, filter }` for the extensions of `filter` (none, every file),
 * or a `{ label, filter, menu }`, a submenu of more of them: they are in the menu the secondary button opens over an entry, with the
 * tools, and report `"action" name path`.
 */
export function files(
    path = ".",
    options: WidgetOptions & {
        filter?: readonly string[];
        textSize?: TextSize;
        multiple?: boolean;
        parent?: boolean;
        sort?: readonly [number, "up" | "down"];
        showHidden?: boolean;
        tools?: readonly (
            | "new_file"
            | "new_folder"
            | "cut"
            | "copy"
            | "paste"
            | "rename"
            | "delete"
            | "upload"
            | "upload_folder"
            | "download"
        )[];
        tree?: boolean;
        actions?: readonly FileAction[];
    } = {},
): View {
    const { filter, textSize, multiple, parent, sort, showHidden, tools, tree, actions, ...rest } =
        options;
    return node("files", {
        ...rest,
        ...drop([
            ["path", path],
            ["multiple", flag(multiple)],
            ["parent", flag(parent)],
            ["sort", sort === undefined ? undefined : [...sort]],
            ["show_hidden", flag(showHidden)],
            ["tools", tools === undefined ? undefined : [...tools]],
            ["tree", flag(tree)],
            ["actions", actions === undefined ? undefined : [...actions]],
            ["filter", filter === undefined ? undefined : [...filter]],
            ["text_size", textSize],
        ]),
    });
}

/**
 * **Where a folder is**: a `path_bar`, one button per folder of `path` from
 * the root to it, as a platform's file dialog shows the folder it lists.
 * `root` is what the root is called (`"/"` by default).
 *
 * A click on a folder reports `"go" path`, the path up to it, and a double
 * click anywhere on the bar `"edit"`, for whoever owns the bar to give the
 * path to a field; `chord` (`"Ctrl+L"`) reports it too while the dialog the
 * bar is in is up. It goes nowhere itself: set its `path` to the folder shown. A path
 * wider than the bar is cut from the left behind a `...` that goes to the
 * folder before the first shown, so the folder shown is always there.
 */
export function pathBar(
    path = "/",
    options: WidgetOptions & { root?: string; chord?: string } = {},
): View {
    const { root, chord, ...rest } = options;
    return node("path_bar", {
        ...rest,
        ...drop([
            ["path", path],
            ["root", root],
            ["chord", chord],
        ]),
    });
}

/**
 * A **file dialog**: the host's, which an application asks a file of and
 * hears one report from.
 *
 * `mode` is what it chooses: `"open"` (a file, or several with `multiple`),
 * `"save"` (the file to write), `"folder"`, or `"manage"`, which chooses
 * nothing and shows the storage with its tools. `kinds` are the kinds of file
 * it reads or writes, each a name and its extensions
 * (`[["WAV", ["wav", "wave"]], ["FLAC", ["flac"]]]`), the first chosen; an
 * open also offers them all at once and every file, and a save offers every
 * file only with `allFiles`, for what writes any name. `path` is where it
 * starts: a folder, or for a save the file it writes, whose name is then
 * typed.
 *
 * It is up while `open` is true, set on it to open and close it. The host
 * draws it (where it is as a {@link pathBar} with back, forward and up, the
 * chooser with the storage's tools, the name, the file type, the buttons)
 * and answers all of it, so what reaches the owner is
 * `"chosen" kind ...paths`, a save's path named with the kind's extension,
 * or `"cancel"`; either takes it down. `Ctrl+L` gives the path to a field,
 * where Enter goes and Escape gives the folders back. A save opens with the
 * name's stem selected, and one over a file the folder holds asks before it
 * replaces it. Beside the chooser are the places: the root, the user's
 * folder natively, and the folders the host's dialogs chose in lately. A
 * folder's dialog chooses the folder selected, or the one typed, and the one
 * shown with neither; an open goes into a folder selected. The chooser orders
 * by the header pressed, shows the hidden files on asking
 * (its eye, or `Ctrl+H`), and keeps both for the next opening.
 *
 * One that opens sound files, or any file, says what the sound file selected
 * is (its rate, depth, channels and length) and plays it, by its button or
 * `Ctrl+Space`, at a level of its own: on the host's own engine, whatever
 * server a script plays on, and its owner hears nothing of it. That engine is
 * the applications', so a host loaded without them has no such row.
 */
export function fileDialog(
    path = ".",
    options: WidgetOptions & {
        mode?: "open" | "save" | "folder" | "manage";
        kinds?: readonly (readonly [string, readonly string[]])[];
        allFiles?: boolean;
        multiple?: boolean;
        title?: string;
        accept?: string;
        open?: boolean;
    } = {},
): View {
    const { mode = "open", kinds, allFiles, multiple, title, accept, open, ...rest } = options;
    return node("file_dialog", {
        ...rest,
        ...drop([
            ["path", path],
            ["mode", mode],
            ["kinds", kinds === undefined ? undefined : kinds.map(([name, exts]) => [name, [...exts]])],
            ["all_files", allFiles === undefined ? undefined : allFiles ? 1 : 0],
            ["multiple", flag(multiple)],
            ["title", title],
            ["accept", accept],
            ["open", flag(open)],
        ]),
    });
}

/** The presentations of a {@link choice}. */
export const CHOICE_VIEWS = ["combo", "radio", "segmented", "tabs", "pager", "list"] as const;

/**
 * One of several: a `choice` over `options` (strings), emitting the chosen
 * `index` -- or, with `values` (a number per option), the number the chosen
 * option stands for, which is what a list of a plugin's parameter writes
 * (`choice(["Room", "Hall"], { values: [0, 1] })`); a `value` set on it lands
 * on the option nearest.
 *
 * `view` is how it is presented, and nothing else about it changes -- the
 * data, the value and the event are the same in all of them:
 *
 * - `"combo"` (the default) -- a field showing the chosen option, with a list
 *   that opens under it. A press opens the list over the window and a press on
 *   a row picks it; a press anywhere else dismisses it.
 * - `"radio"` -- every option on a row of its own, a mark beside the chosen
 *   one.
 * - `"segmented"` -- the options side by side in one bar.
 * - `"tabs"` -- the options as tabs, each as wide as its name; the ones that
 *   do not fit gather under a last one, whose list holds them.
 * - `"pager"` -- two arrows and the position between them.
 * - `"list"` -- every option on a row of its own, the chosen one lit.
 *
 * Because the value is the index in every view, a choice **bound** to a
 * {@link stack}'s `index` is tabs or a pager with nothing new on the wire --
 * which is what {@link tabs} and {@link pager} build. The list is the host's,
 * so a bound choice drives its target with no round trip through the page.
 * With the focus, the arrows move the choice and Enter opens a combo's list.
 *
 * It was called `menu`. That name is the tree of entries now ({@link menu}): a
 * menu reports verbs, and this reports a value, like every other control.
 */
export function choice(
    options: readonly string[] = [],
    rest: WidgetOptions & {
        index?: number | Param;
        label?: string;
        view?: (typeof CHOICE_VIEWS)[number];
        values?: readonly number[];
        textSize?: TextSize;
        /**
         * Puts the `label` beside the field, at its left, in a column that wide: a
         * length, a size role (`"caption_w"`) so that the fields of a form line
         * up, or `"fit"` for the caption's own width. Without one, or at `0`, it
         * stands over the field.
         */
        labelW?: Length;
    } = {},
): View {
    const { index, label: text, labelW, view: look, values, textSize, ...others } = rest;
    if (look !== undefined && !CHOICE_VIEWS.includes(look)) {
        throw new Error(
            `unknown choice view '${String(look)}'; use one of ${CHOICE_VIEWS.join(", ")}`,
        );
    }
    if (values !== undefined && values.length !== options.length) {
        throw new Error(`${values.length} values for ${options.length} options`);
    }
    return node("choice", {
        ...others,
        options: [...options],
        ...drop([
            ["index", index], ["label", text], ["label_w", labelW], ["view", look],
            ["values", values === undefined ? undefined : values.map(Number)],
            ["text_size", textSize],
        ]),
    });
}

/**
 * One entry of a {@link menu}.
 *
 * `verb` is what a pick reports -- the entry's `label` when it names none. What
 * the entry *is* follows from what else it carries:
 *
 * - nothing more -- an **action**: a pick reports the verb.
 * - `checked` -- a **check**: a pick flips it and reports the verb with the
 *   new state (`1` or `0`) after it.
 * - `group` -- **one of several**: the entries of one list that share a group
 *   name. A pick turns this one on and the rest of its group off, and reports
 *   the verb. `checked` says which one starts on.
 * - `menu` -- a **submenu**: a menu of its own, opened beside the entry.
 * - `recent` -- an **Open Recent**: a submenu the host fills as it opens,
 *   with the files used recently whose extension is one of these (every
 *   file for none), each named with its folder beside it. A pick reports
 *   `open_recent` and the file's path; the host's list of what was used is
 *   every application's, kept across runs. `"projects"` in place of the
 *   kinds lists the projects the host has been in, a pick reporting
 *   `open_recent_project` and the project's folder.
 * - `midiInputs` -- the **MIDI inputs there are**: a submenu the host fills as
 *   it opens, every input and then each one by name, the one the verb's action
 *   reads marked. A pick reports the verb and the name, empty for every input.
 * - `midiOutputs` -- the same with the **MIDI outputs there are**, its value the
 *   label of the row that names none.
 *
 * `enabled: false` leaves the entry in its list and out of reach. `icon` is
 * an icon's name or one character drawn before the label, as on {@link button}.
 * `aside` is what the entry says beside its label, smaller and quieter and cut
 * first: a recent file's folder after its name. `short` is what the button that
 * opens the list shows while this entry is the choice in force, in place of its
 * own `label`.
 *
 * The state an entry holds is a prop like any other: the host flips it where
 * it is drawn, reports it, and a query reads it back -- it is whoever owns the
 * window that keeps it.
 */
export function entry(
    label: string,
    verb?: string,
    options: {
        checked?: boolean;
        group?: string;
        enabled?: boolean;
        icon?: string;
        aside?: string;
        short?: string;
        menu?: MenuTree;
        recent?: string[] | "projects";
        midiInputs?: boolean;
        midiOutputs?: string;
    } = {},
): Record<string, unknown> {
    const out: Record<string, unknown> = { label };
    if (verb !== undefined) out.verb = verb;
    if (options.checked !== undefined) out.checked = options.checked;
    if (options.group !== undefined) out.group = options.group;
    if (options.enabled !== undefined) out.enabled = options.enabled;
    if (options.icon !== undefined) out.icon = options.icon;
    if (options.aside !== undefined) out.aside = options.aside;
    if (options.short !== undefined) out.short = options.short;
    if (options.menu !== undefined) out.menu = [...options.menu];
    if (options.recent !== undefined)
        out.recent = options.recent === "projects" ? "projects" : [...options.recent];
    if (options.midiInputs !== undefined) out.midi_inputs = options.midiInputs;
    if (options.midiOutputs !== undefined) out.midi_outputs = options.midiOutputs;
    return out;
}

/**
 * A **menu**: a tree of entries, as the value of a `menu` or a `context` prop.
 *
 * Each argument is an {@link entry}, the string `"-"` for a separator, or a
 * plain string for the shortest action -- one whose label is its verb:
 *
 * ```ts
 * menu(entry("Open", "open"), "-", "Quit");
 * ```
 *
 * A menu is not a node: it opens over the tree, in the host's popup layer, so
 * it is the value of a prop and is shown in the three places a prop puts it --
 * `view({ menu })` is the window's menu bar, `button({ menu })` the list under
 * a button, and `context` on any widget the menu the secondary button opens
 * there.
 */
export function menu(...entries: MenuItem[]): MenuItem[] {
    for (const item of entries) {
        if (typeof item !== "string" && (typeof item !== "object" || item === null)) {
            throw new TypeError(
                `a menu holds entries, "-" or plain strings, got ${String(item)}`,
            );
        }
    }
    return [...entries];
}

/**
 * The symbol set of the host's embedded face: `ICON.play`, `ICON.check`, ...
 * what an `icon` prop names with no typeface loaded. Any other character is an
 * icon too wherever a typeface that has it is loaded; these are the ones that
 * draw with none. Written as escapes: a source file is ASCII, and these are
 * not.
 */
export const ICON = {
    check: "\u2713",
    close: "\u2715",
    left: "\u2190",
    up: "\u2191",
    right: "\u2192",
    down: "\u2193",
    play: "\u25b6",
    stop: "\u25a0",
    record: "\u25cf",
    pause: "\u23f8",
    loop: "\u21bb",
    menu: "\u2261",
    bullet: "\u2022",
    pointUp: "\u25b4",
    pointRight: "\u25b8",
    pointDown: "\u25be",
    pointLeft: "\u25c2",
} as const;

/**
 * A `separator`: a line between two groups of a strip.
 *
 * It has one thickness and no orientation of its own -- in a row it stands, in
 * a column it lies; the cell it is given says which. With a `weight` it is the
 * **spring** that takes the strip's leftover and pushes what follows it to the
 * far edge. `line: false` keeps the space and draws no line.
 */
export function separator(options: WidgetOptions & { line?: boolean } = {}): View {
    const { line, ...rest } = options;
    return node("separator", { ...rest, ...drop([["line", flag(line)]]) });
}

/**
 * A `progress` bar over `value` in `0..1`.
 *
 * With no value it is **indeterminate**: a band sweeping the bar, which says
 * "working" without claiming how far. That is the only time it asks the page
 * to keep repainting; a bar that shows a fraction is a still picture until the
 * next `set({ value })`.
 */
export function progress(
    value?: number | Param,
    options: WidgetOptions & { label?: string; textSize?: number } = {},
): View {
    const { label: text, textSize, ...rest } = options;
    return node("progress", {
        ...rest,
        ...drop([["value", value], ["label", text], ["text_size", textSize]]),
    });
}

/**
 * A `code` editor: `text` in the monospaced face, with its line numbers, the
 * line the caret is on, a selection and the caret, scrolled on both axes.
 *
 * It edits as a code editor does: by grapheme, word and line, Shift
 * extending; two clicks a word, three a line, a press on a line's number the
 * line; cut, copy and paste through the host's clipboard; undo and redo with
 * a run of typing as one step. `indent` is a level -- a number of spaces (4 by
 * default) or `"tab"`: **Tab** inserts one or indents the lines selected,
 * Shift+Tab takes one off, Backspace in a line's leading spaces goes back one,
 * and Enter keeps the line's indentation, a level more after a line that
 * opens a block in `language` (`"python"` or `"javascript"`), which also colors
 * the text by its syntax, in the theme's `syntax_` roles. Tab stays in the
 * editor; Ctrl+Tab moves the focus on. `lineNumbers: false` takes the numbers
 * away.
 *
 * It types code as code is typed: a bracket or a quote brings the one that
 * closes it, which is typed over, and Ctrl+/ comments the lines selected or
 * uncomments them. The bracket by the caret is marked with its pair, and the
 * other places the selected text stands are marked too. Ctrl+F opens a bar to
 * find and replace (case, a regular expression, a whole word), Ctrl+Alt+G one
 * to go to a line, and F3 or Ctrl+G finds the next match, with Shift the
 * previous; the editor's commands `find`, `find_next`, `find_previous`,
 * `replace_all`, `go_to_line` and `toggle_comment` do the same for a menu or a
 * verb.
 *
 * It evaluates by telling whoever owns the window, which runs the code:
 * Shift+Enter reports the line or the selection and Ctrl+Enter the block
 * (the cell between `// %%` markers, else the top-level statement under the
 * caret, or with `paragraph: true` the statements no blank line separates),
 * moving the caret past it, each as the event `"evaluate"` with the code and
 * its first line (from 1); what was evaluated flashes. Ctrl+. reports
 * `"interrupt"`; the commands `evaluate_line`, `evaluate_block`, `interrupt`
 * and `restart` report the same for a menu or a verb.
 *
 * Its language help is asked of the owner the same way and drawn over the
 * window: a name begun, a dot or Ctrl+Space reports `"complete"` with the
 * text, a line (from 1) and a column (from 0), answered by
 * `set({ completions: [{ name, kind, typed }, ...] })`, a list walked by Up and
 * Down and taken by Enter; a `(` or a `,` reports `"signatures"` while the
 * call is followed, answered by
 * `set({ signature: { name, params, index, bracket, doc } })`; the pointer
 * resting on a name reports `"inspect"`, answered by
 * `set({ inspected: { name, kind, signature, doc } })`; Ctrl+D reports `"help"`
 * with the name.
 *
 * Its text is reported by `query` (`text`, with `line`, `column`, `selected`,
 * `dirty`, the bar's query `find` and how many matches it has, `found`), and the event `"dirty"` with `1` or `0` says when the text
 * stops or starts again being the one last marked saved -- by
 * `set({ saved: 1 })`, or by a `set({ text })` that replaces it;
 * `set({ saved: 0 })` marks it as one no file holds. After
 * `set({ kept: 1 })`, which says its owner holds the text as it is, the next
 * change reports `"dirty"` again although it was dirty already.
 * `set({ read_again: text })` puts a file's text in as one step of the
 * history, so an undo takes it back to what the editor had, and marks it
 * saved: the file read again after another program changed it.
 *
 * Files dragged over its text are taken: the caret is drawn where their
 * paths would go, and let go they are inserted there as plain text, one a
 * line, as a paste is, each relative to `base` for a file inside that folder
 * and absolute for any other.
 */
export function code(
    text = "",
    options: WidgetOptions & {
        language?: string;
        indent?: number | "tab";
        lineNumbers?: boolean;
        paragraph?: boolean;
        textSize?: TextSize;
        /** The folder a path dropped on it is written from. */
        base?: string;
    } = {},
): View {
    const { language, indent, lineNumbers, paragraph, textSize, base, ...rest } = options;
    return node("code", {
        ...rest,
        ...drop([
            ["text", text === "" ? undefined : text],
            ["language", language],
            ["indent", indent],
            ["line_numbers", flag(lineNumbers)],
            ["paragraph", flag(paragraph)],
            ["text_size", textSize],
            ["base", base],
        ]),
    });
}

/**
 * A `docs` panel: the documentation of a set of books, read as an editor's
 * documentation panel reads it.
 *
 * `books` are their tables of contents, each
 * `{ prefix, title, parts: [{ title, chapters: [...] }] }` with a chapter
 * `{ title, path, children }`, and `documents` the Markdown of each document
 * by its path (a set of `documents` adds to those held, a path set to `null`
 * takes one away). The panel draws it all: a start page listing every book, a
 * book's contents, a document with its headings, lists, tables and code
 * (Python and JavaScript in the colors of their syntax, each block with a copy
 * button) and its pictures, back and forward along a strip that says where the
 * page is.
 *
 * `roots` says where the documents were read from: an object from the prefix a
 * document's path starts with to its directory (`{ "": "/books/main" }`). A
 * picture a document names (a PNG or a JPEG) is read from there by the host,
 * relative to the document -- in a page, from the page's storage -- and drawn
 * at its own size, narrowed to the page; one it cannot read is written as its
 * description.
 *
 * `folder` names the verb that chooses the documentation's folder: the strip
 * then ends in a folder button, after find, and a press on it asks for that
 * verb as a menu entry naming it would.
 *
 * Ctrl+F finds in the page and Ctrl+Shift+F searches every document. A link
 * to another document opens it, at its heading; a link out of the
 * documentation is reported as the event `"link"` with its address, for the
 * page to open. `set({ open: "path#anchor" })` goes to a document (`""` to the
 * start page), and `set({ help: { name, qualname, fullname, text, source } })`
 * opens the section that is the name asked about, a document named after it,
 * or the section that says it most; else `text`, a session's own help for it.
 * Its query reports the `page` shown, a search's `results` and the matches
 * `found` in the page.
 */
export function docs(
    options: WidgetOptions & {
        books?: unknown[];
        documents?: Record<string, string | null>;
        roots?: Record<string, string>;
        folder?: string;
        textSize?: TextSize;
    } = {},
): View {
    const { books, documents, roots, folder, textSize, ...rest } = options;
    return node("docs", {
        ...rest,
        ...drop([
            ["books", books],
            ["documents", documents],
            ["roots", roots],
            ["folder", folder],
            ["text_size", textSize],
        ]),
    });
}

/**
 * A `post` window: the lines a session writes, as it writes them.
 *
 * Written to by a set of its kind -- `set({ out: text })` for output, `err`
 * for an error, `result` for a value (shown `-> value` on a line of its
 * own), `info` for a notice (always on a new line) -- and emptied by
 * `set({ clear: 1 })`. Output and errors continue the line left open, so two
 * writes with no line's end between them share a line. Each kind is drawn in
 * a role of the theme.
 *
 * It keeps `keep` lines (20000 by default; the oldest go), wraps a long line
 * at its width unless `wrap: false`, and follows the newest line while the
 * reader is at the end: scrolling up stops following and coming back down
 * resumes it, and `autoscroll: false` never follows. A hand selects by
 * dragging (two clicks a word, three a line) and copies with the platform's
 * key; its menu copies, selects all, clears and switches the autoscroll. Only
 * the rows seen are measured and drawn, so a large write costs the write.
 *
 * `tools: true` gives it a strip of tools along its top: clear (which reports
 * `"clear"`) and autoscroll (which reports `"autoscroll" 1` or `0`). A window
 * that names it as its `header` draws that strip in its header, in a dock its
 * panel's bar or a row under its tabs.
 */
export function post(
    options: WidgetOptions & {
        keep?: number;
        wrap?: boolean;
        autoscroll?: boolean;
        tools?: boolean;
        textSize?: TextSize;
    } = {},
): View {
    const { keep, wrap, autoscroll, tools, textSize, ...rest } = options;
    return node("post", {
        ...rest,
        ...drop([
            ["keep", keep],
            ["wrap", flag(wrap)],
            ["autoscroll", flag(autoscroll)],
            ["tools", flag(tools)],
            ["text_size", textSize],
        ]),
    });
}

/**
 * **Tabs**: a row of `titles` over the `pages` they show, one at a time.
 *
 * A shortcut onto the model -- a {@link choice} in its `"tabs"` view and the
 * `index` of a {@link stack} over one {@link param} -- so it adds nothing to the
 * wire: the hidden pages keep their place in the tree, and flipping one costs no
 * round trip through the page. `index` is the page shown first, or a
 * {@link param} of the script's, which is then what reads and sets the page.
 */
export function tabs(
    options: WidgetOptions & { titles: readonly string[]; index?: number | Param },
    ...pages: GuiNode[]
): View {
    const { titles, index, ...rest } = options;
    if (titles.length !== pages.length) {
        throw new Error(
            `tabs: ${titles.length} titles for ${pages.length} pages -- one title per page`,
        );
    }
    const [page, own] = pageOf(index);
    const built = panel(
        { ...rest, flow: "col", margin: 0, gap: 0 },
        choice(titles, { view: "tabs", index: page }),
        stack({ index: page }, ...pages),
    );
    return own ? built.ownParam(page) : built;
}

/**
 * The parameter a strip and its pages share, and whether it is theirs: the
 * script's own, or one each copy of the view has.
 */
function pageOf(index: number | Param | undefined): [Param, boolean] {
    return index instanceof Param ? [index, false] : [param(index ?? 0), true];
}

/**
 * A **pager**: the `pages` one at a time, over two arrows and the position
 * between them. The same composition as {@link tabs}, in the `"pager"` view of
 * the {@link choice}.
 */
export function pager(
    options: WidgetOptions & { index?: number | Param } = {},
    ...pages: GuiNode[]
): View {
    const { index, ...rest } = options;
    const [page, own] = pageOf(index);
    const built = panel(
        { ...rest, flow: "col", margin: 0, gap: 0 },
        stack({ index: page }, ...pages),
        choice(pages.map((_, n) => String(n + 1)), { view: "pager", index: page }),
    );
    return own ? built.ownParam(page) : built;
}

/**
 * A **toolbar**: a row of tools as tall as the tools are.
 *
 * A shortcut onto a hugging, **packed** `row` -- each tool as wide as what it
 * says: put flat buttons in it (`flat: true`), a {@link separator} between the
 * groups, and a `separator({ weight: 1 })` where the rest should go to the far
 * edge.
 */
export function toolbar(options: GroupOptions = {}, ...children: GuiNode[]): View {
    return panel({ ...options, flow: "row", hug: true, pack: true }, ...children);
}

/** A {@link dialog}'s own options, beside a group's. */
export interface DialogOptions extends GroupOptions {
    flow?: string;
    /** A sentence under the title, quieter. */
    description?: string;
    /**
     * Makes it an **alert dialog**, which asks before something is done: no
     * close button, and a press beside it does nothing.
     */
    alert?: boolean;
    /** A dialog of settings, which is wider. */
    wide?: boolean;
    /**
     * A dialog that holds a browser (a file dialog's): as large as the
     * window lets it, and what in it has a `weight` shares the height it gets.
     */
    large?: boolean;
    /**
     * A **popover**: it stands where the press that brought it up was,
     * narrower than a dialog, with no close button and nothing dimmed behind
     * it.
     */
    popover?: boolean;
    /**
     * Whether it is up: `false` defines it closed, in the window and
     * numbered but taking no room and not drawn until its `open` is set.
     */
    open?: boolean;
}

/**
 * A **dialog**: a {@link layout} that stands over the window and takes every
 * press while it exists.
 *
 * It is drawn as a card centred over the window -- over the whole dock, for a
 * window docked in one -- rather than placed by its parent's flow, as wide as
 * a dialog is (`wide` for one of settings, which is wider) or as its content
 * needs, and as tall as its content, with the window dimmed behind it;
 * nothing behind it can be reached, by the pointer or by Tab, which comes
 * round inside it. `title` heads it, and `description` is a sentence under
 * the title, quieter. As it comes up the keys go to its first field, or else
 * to its button marked `default`; as it goes they go back to what had them.
 *
 * It is up from the moment it is defined until it is **freed** -- which is how
 * it is closed (`WidgetHandle.free`) -- or until its `open` is set false.
 * `open: false` defines it closed: it is in the window, numbered, and takes no
 * room and is not drawn until its `open` is set true, which is how a window
 * holds a dialog from the start and brings it up and down with no node
 * defined or freed. Escape, its close button and a press beside it ask it to
 * go: the dialog reports `"cancel"`, and freeing it, or setting its `open`
 * false, is yours. `alert` makes it an **alert dialog**, which asks before something is
 * done: it has no close button, a press beside it does nothing, and only
 * Escape and its own buttons answer it. `large` makes it a dialog that holds
 * a browser (a file dialog's): as large as the window lets it, a margin round
 * it, up to its most, and what in it has a `weight` shares the height it
 * gets, so a smaller window shortens that part rather than cutting the
 * dialog. `popover` makes it a **popover**: it stands where the press that
 * brought it up was, its corner there as a context menu's is, narrower than
 * a dialog, with no close button and nothing dimmed behind it; a press
 * beside it asks it to go, as beside any dialog.
 */
export function dialog(options: DialogOptions = {}, ...children: GuiNode[]): View {
    const { description, alert, wide, large, popover, open, ...rest } = options;
    const own = drop([
        ["description", description],
        ["alert", flag(alert)],
        ["wide", flag(wide)],
        ["large", flag(large)],
        ["popover", flag(popover)],
        ["open", flag(open)],
    ]);
    return layout({ ...rest, ...own, modal: true, hug: !large }, ...children);
}

// ---- the heavy views ----

/**
 * The editor-grade `waveform` view, fed its samples by `cache`/`path`/
 * `buffer`/`data`/`blob` (the host's precedence order).
 *
 * Every channel is drawn -- stacked lanes sharing the time axis, or per-color
 * overlaid traces with `overlay`. The rulers, the selection, the playhead and
 * the navigation group are the shared timeline chrome; `rulerY` labels the
 * amplitude axis (`"norm"`, `"db"`, `"bits"`, `"percent"`, `"off"`).
 * Dragging on the view selects (and emits `"selection" start len`), Shift+drag
 * pans, the wheel zooms.
 *
 * `rulerY` **labels** the axis and does not map it: the picture is linear in
 * amplitude whichever unit is named, and `"db"` is a ladder of rungs drawn at
 * the amplitudes those decibels are. So what a reading names and what an edit
 * writes at a height are one value, and editing is in linear amplitude and only
 * there.
 */
export function waveform(
    options: SourceOptions & SegmentsOptions & TimelineOptions & {
        /** The peak-pyramid bucket size (default 256). */
        baseBucket?: number;
        /** Draw the channels as overlaid traces instead of stacked lanes. */
        overlay?: boolean;
        /** The channels drawn folded, as in {@link signal}. */
        folded?: readonly number[];
        /** The channels an edit acts on, as in {@link signal}. */
        edited?: readonly number[];
        /** The amplitude-axis ruler: it labels the axis, it does not map it. */
        rulerY?: string;
        /** The integer resolution `rulerY: "bits"` labels (default 16). */
        bitDepth?: number;
        /**
         * The value domain the trace is drawn over, `[-1, 1]` (full-scale
         * audio) when omitted. A named domain is ruled with its own numbers,
         * since `db`/`bits`/`percent` are units of full scale.
         *
         * A column is the min/max of what the signal did in that pixel, never
         * extended to the zero line -- the body of a zoomed-out waveform is the
         * data filling it, not a fill the drawing adds. Zoomed in far enough,
         * each sample is marked with a dot.
         */
        min?: number | Param;
        /** The top of the value domain (see `min`). */
        max?: number | Param;
        /**
         * **The stack the picture is**, back to front -- `"peak"` (the
         * envelope), `"rms"` (the level body), `"signal"` (the reconstruction
         * between the samples), the loudness curves, `"spectrogram"` (the
         * texture) -- as one space-separated string or as a list whose entries
         * say what a layer does with itself ({@link SignalLayer}). The default
         * is `"peak rms"`, and the whole of it is in {@link signal}. A stack
         * is a prop of *one* view and not two views layered: a view paints its
         * own field before it draws, so the second would hide the first.
         */
        layers?: SignalLayers;
        /** The same prop under its older name. */
        measure?: string;
        /**
         * The **loudness** layer's own scale, for the `momentary` and `short`
         * measures: `loudnessTarget` is the line the curve is read against and
         * the zero of the scale (-23 LUFS, EBU R 128's programme loudness, by
         * default), `loudnessScale` how far over it the scale reaches in LU (9,
         * EBU Tech 3341's default scale, or 18; the bottom is twice that under
         * the target), `loudnessRuler` draws the layer's own LU ruler on the
         * right of the body, and `loudnessStats` writes the numbers over the
         * picture -- the integrated loudness, the range, the true peak and the
         * ratio between the last two, over the selection where there is one.
         * A loudness layer needs `sampleRate` to mean anything, since its
         * windows are counted in samples.
         */
        loudnessTarget?: number;
        /** How far over the target the LU scale reaches (see `loudnessTarget`). */
        loudnessScale?: number;
        /** Draw the layer's own LU ruler (see `loudnessTarget`). */
        loudnessRuler?: boolean;
        /** Write the loudness numbers over the picture (see `loudnessTarget`). */
        loudnessStats?: boolean;
        /**
         * The samples are **being written into as they are drawn** -- a take you
         * are recording. The picture stops at the buffer's write frontier and
         * the axis past it stays empty; see `signal`.
         */
        fills?: boolean;
    } = {},
): View {
    const {
        cache, path, buffer, segments, data, blob, channels, baseBucket, overlay,
        folded, edited, rulerY, bitDepth, min, max, layers, measure, fills,
        loudnessTarget, loudnessScale, loudnessRuler, loudnessStats, ...timeline
    } = options;
    return node("signal", {
        view: "trace",
        ...timelineProps(
            timeline,
            drop([["unit", rulerY], ["bit_depth", bitDepth], ["min", min], ["max", max]]),
        ),
        ...sourceProps({ cache, path, buffer, segments, data, blob, channels }),
        ...drop([
            ["base_bucket", baseBucket],
            ["overlay", flag(overlay)],
            ["folded", folded === undefined ? undefined : [...folded]],
            ["edited", edited === undefined ? undefined : [...edited]],
            ["layers", layers],
            ["measure", measure],
            ["fills", flag(fills)],
            ["loudness_target", loudnessTarget],
            ["loudness_scale", loudnessScale],
            ["loudness_ruler", flag(loudnessRuler)],
            ["loudness_stats", flag(loudnessStats)],
        ]),
    });
}

/**
 * The editor-grade `spectrogram` (STFT time-frequency) view, fed like the
 * `waveform` and carrying the same chrome -- here `yStart`/`yLen` slice the
 * **frequency** display axis.
 *
 * The analysis: `windowSize` is the FFT size (a power of two, default 1024)
 * and `hop` the frame advance (default half the window; raised only for a
 * take longer than a transform keeps, some six minutes at the defaults -- the
 * host shows the stretch on screen at the detail the screen can show, so a
 * take's length does not coarsen it). A `cache` is the analysis already made
 * (`data.stftCache` builds one). The display is live:
 * the dB window `[dbFloor, dbCeil]` sets the contrast, `freqScale` picks the
 * frequency axis (`"log"`, the default, `"linear"`, `"mel"`, `"bark"` or
 * `"note"`) and `colormap` picks 0 viridis / 1 magma / 2 grayscale. `"note"`
 * spans the MIDI notes 0 to 127 with an even step a semitone (about 8 Hz to
 * 12.5 kHz), its ruler naming the equal-tempered notes at `tuning`, the
 * reference A4 in hertz (default 440). `wintype` is the
 * analysis window's shape, as an FFT's: `0` Hann (the default), `-1`
 * rectangular, `1` sine, `2` Welch, `3` Hamming, `4` Blackman. `normalize`
 * draws each frequency band at its own scale, its loudest at the top of the
 * colours, so a band with little energy is not left dim beside a loud one.
 * Every pixel shows a magnitude the analysis measured, a bin or a column
 * larger than a pixel drawn as a block; `interpolate` draws it smooth
 * instead, a curve through the bins and a line between the columns, which
 * shows between them values nothing measured.
 */
export function spectrogram(
    options: SourceOptions & SegmentsOptions & TimelineOptions & {
        /** How wide the `brush` step paints, in pixels (default 16). */
        brush?: number;
        /**
         * The analysis window an edit of the region is made with, in samples,
         * where it is not the picture's: the status bar says how far past the
         * region it reaches.
         */
        editWindow?: number;
        windowSize?: number;
        hop?: number;
        dbFloor?: number;
        dbCeil?: number;
        freqScale?: string;
        /** The legacy boolean alias of `freqScale`: log against linear. */
        logFreq?: boolean;
        colormap?: number;
        /** The analysis window's shape, as an FFT's `wintype`. */
        wintype?: number;
        /** Each frequency band at its own scale. */
        normalize?: boolean;
        /** Drawn smooth between the bins and the columns, rather than in blocks. */
        interpolate?: boolean;
        /** The reference A4 of a `"note"` axis, in hertz. */
        tuning?: number;
        /**
         * **The stack the texture is one layer of** -- which is how a wave goes
         * *over* a spectrogram rather than beside it:
         * `layers: ["spectrogram", { draw: "peak", y: "box" }]` is one element,
         * one time axis, one selection, one playhead. Documented whole in
         * {@link signal}; the `y` is what keeps two quantities off one
         * vertical.
         */
        layers?: SignalLayers;
        /** The frequency ruler: `"hz"` (the default) or `"off"`. */
        rulerY?: string;
        /** The channels drawn folded, as in {@link signal}. */
        folded?: readonly number[];
        /** The channels an edit acts on, as in {@link signal}. */
        edited?: readonly number[];
    } = {},
): View {
    const {
        cache, path, buffer, segments, data, blob, channels, folded, edited, windowSize,
        hop, dbFloor, dbCeil, freqScale, logFreq, colormap, wintype, normalize,
        interpolate, tuning, layers, rulerY, editWindow, ...timeline
    } = options;
    return node("signal", {
        view: "spectrogram",
        ...timelineProps(timeline, drop([["unit", rulerY]])),
        ...sourceProps({ cache, path, buffer, segments, data, blob, channels }),
        ...drop([
            ["folded", folded === undefined ? undefined : [...folded]],
            ["edited", edited === undefined ? undefined : [...edited]],
            ["window_size", windowSize],
            ["hop", hop],
            ["edit_window", editWindow],
            ["db_floor", dbFloor],
            ["db_ceil", dbCeil],
            ["freq_scale", freqScale],
            ["log_freq", flag(logFreq)],
            ["colormap", colormap],
            ["wintype", wintype],
            ["normalize", flag(normalize)],
            ["interpolate", flag(interpolate)],
            ["tuning", tuning],
            ["layers", layers],
        ]),
    });
}

/**
 * A `plot` of a signal: x/y rulers, multichannel lanes and a hover readout.
 * Still by default, with no zoom, pan or edit; `navigable: true` makes it the
 * {@link waveform}'s view, which zooms and pans its time axis with the audio
 * editor's rulers and gestures (and a spectrum, its frequency axis). `view`
 * picks the presentation: `"signal"` (the default; value against time, the
 * whole sequence always drawn) or `"spectrum"` (the averaged magnitude
 * spectrum, analyzed host-side with the shared-core FFT, its decibels fitted
 * to the levels it reached where `dbFloor`/`dbCeil` do not name them). Omit
 * a side of `[min, max]` and the value axis auto-fits the data (navigable,
 * it is full scale over audio and fitted on a value axis); the string
 * `"auto"` releases a side live. `rulerY: "value"` says the samples are plain values rather
 * than audio, such as a sequence or an envelope: no marks past full scale and
 * no curve reconstructed between the samples, which belong to audio.
 */
export function plot(
    options: SourceOptions & {
        view?: string;
        overlay?: boolean;
        sampleRate?: number;
        min?: number | string | Param;
        max?: number | string | Param;
        ruler?: string;
        rulerY?: string;
        fftSize?: number;
        dbFloor?: number;
        dbCeil?: number;
        freqScale?: string;
        /** The layer stack the columns are drawn as -- see {@link signal}. */
        layers?: SignalLayers;
        /** The same prop under its older name. */
        measure?: string;
        label?: string;
        /** Whether it zooms and pans as the {@link waveform} does. */
        navigable?: boolean;
        /**
         * The axis pair written the long way, merged over the flat chrome
         * options per axis (what it names wins).
         */
        axes?: AxisPair;
    } = {},
): View {
    const {
        cache, path, buffer, data, blob, channels, view, overlay, sampleRate,
        min, max, ruler, rulerY, fftSize, dbFloor, dbCeil, freqScale, layers, measure,
        label: text, navigable, axes: pair, ...rest
    } = options;
    // A plot is the trace (or the spectrum) of a signal; whether it
    // navigates is a capability, not a different element.
    return node("signal", {
        ...rest,
        view: PLOT_VIEW[view ?? "signal"] ?? view,
        navigable: navigable ? 1 : 0,
        ...sourceProps({ cache, path, buffer, data, blob, channels }),
        ...axes(
            drop([["unit", ruler], ["sample_rate", sampleRate]]),
            drop([["unit", rulerY], ["min", min], ["max", max]]),
            pair,
        ),
        ...drop([
            ["overlay", flag(overlay)],
            ["fft_size", fftSize],
            ["db_floor", dbFloor],
            ["db_ceil", dbCeil],
            ["freq_scale", freqScale],
            ["layers", layers],
            ["measure", measure],
            ["label", text],
        ]),
    });
}

// ---- the live views (the audio server's data) ----

/**
 * A level `meter` on `bus`, read from the audio server's shared segment every
 * frame -- no OSC per frame at all.
 *
 * At `rate` `"audio"` (the default) it meters an audio bus -- bus 0 is the first
 * hardware output, so `meter()` is the console meter on the left out -- reading
 * the level the server publishes per block. That level is the **peak of every
 * sample of the block**, held with a decay, so a transient is caught even
 * though the display refreshes far slower than the engine. At `"control"` it
 * reads a control bus's value instead: pair that with the `meter` UGen,
 * which applies the same ballistics to any signal. `channels` meters that many
 * **adjacent** buses, one column each.
 *
 * **The scale.** An audio level is an amplitude, so it is drawn in
 * **decibels**; a control bus carries whatever the script put there, so it is
 * drawn over `min`..`max` (default `0`/`1`). `scale` of `"db"` or `"linear"`
 * settles it either way. A decibel meter bottoms out at `floorDb` (-60 dB, the
 * strip a mix is read on) or at the dynamic range of a resolution -- `bits` 16
 * is -96 dB, 24 is -144, and a 32-bit float carries a 24-bit significand so it
 * takes 24 as well. `ruler` puts the numbers on the `"left"` (the default for a
 * decibel meter) or the `"right"`, and `false` leaves the column bare; a meter
 * with no room for them drops them by itself.
 *
 * **The peak mark** is the hairline across the column: the loudest reading,
 * held `hold` seconds (1.5 by default) and then falling at `decay` decibels per
 * second (20, the field's rate). `hold` of 0 draws no mark.
 *
 * **The clip lamp** sits over the column and stays lit once the signal was
 * flattened, through a pause and a stop, until it is clicked or the transport
 * the window reads starts to roll again. It is the lamp of what the bus
 * carries: another `bus` puts it out, unless `source` names what the meter is
 * of (a file, a track), and then another `source` does and the bus may change
 * under it. What counts as an
 * over is a **run** of samples at full scale, which only something walking
 * samples can see: point `clip` at the first of `channels` control buses
 * written by the `clipCount` UGen and the widget differences the count.
 * With no such bus it lights on the level alone reaching the top of the scale,
 * which is exact for exceeding full scale and blind to how many samples did.
 * The lamp takes a share of the meter's height, so it grows with it, and how far
 * past full scale the signal went is written inside it, in decibels: with as
 * many decimals as fit, not at all where no readable figure fits, and whole in
 * the meter's tip.
 *
 * `readout` of `false` drops **every number the meter writes** -- the level at
 * its foot and the lamp's figure -- and `ruler` of `false` drops the ladder. The
 * two together are a **bare column**, which is a meter and not a degraded one:
 * it is what a strip of them down the edge of a track header is, where there is
 * no room for either and the picture is the whole of what it has to say.
 * The level at the foot is written only where `reading` of `true` asks for
 * it: the columns and the ladder already say it. A lamp is a box of a fixed
 * size, so its figure (two decimals, `+1.11`) is written smaller to fit it
 * rather than widening the meter, as a ruler's labels are.
 *
 * **Sample peak or true peak.** `peak` says what the level on the bus is:
 * `"sample"` (the default, the block's largest sample, which is what an audio
 * bus publishes) or `"true"`, the peak of the reconstructed signal a `truePeak`
 * UGen writes to a control bus. A true peak is read against the **-1 dBTP**
 * ceiling rather than full scale, so the lamp lights where a delivery
 * specification says the signal is too hot. It takes effect with
 * `rate: "control"`: an audio meter reads the published sample peak and stays a
 * sample meter whatever it is told.
 *
 * **A range across zero is a signed value, not a level.** With `min` below zero
 * and `max` above it, the column stands on the zero and runs up or down from
 * it, there is no peak mark, and the reading at its foot is the channel
 * furthest from zero, sign and all.
 *
 * **What is taken away hangs from the top**: `origin: "top"` turns a plain range
 * over, so the column comes down from `max` to the value -- a compressor's gain
 * reduction, `meter(bus, { rate: "control", min: -24, max: 0, origin: "top" })`.
 * It is empty at `max`, one colour, and reads the channel most is taken from.
 *
 * **The colours** are `zones`. By default a level is graded -- green is
 * headroom, amber is using it, red is about to run out -- and a range across
 * zero is one colour. `zones: true` grades any meter, a range across zero by
 * distance from the zero, the same on both sides; `zones: false` is one
 * colour. A list of `[value, colour]` or `[value, colour, shape]` stops sets
 * the zones yourself, in the axis' own units (decibels on a decibel meter, the
 * value itself on a plain one): each colour starts at its value and the first
 * also covers everything below it. `shape` is how the colour passes to the
 * next stop's: `"step"` (the default) holds it to an edge, `"lin"` blends
 * straight across, and a number bends the blend the way a knob's `curve` bends
 * its travel. A colour is `"#rrggbb"` or the name of a theme role
 * (`"meter_low"`, `"meter_mid"`, `"meter_high"`), which follows the theme.
 * `[[-1, "#d04040"], [0, "#40c060"]]` colours a signed value by its sign, and
 * `[[-60, "meter_low"], [-18, "meter_low", "lin"], [-17, "meter_mid"],
 * [-7, "meter_mid", "lin"], [-6, "meter_high"]]` is the level scale itself.
 *
 * The meter is **thin**: it asks for one narrow column per channel and its
 * ladder's strip, and stays elastic on the height, since a level is read by how
 * far up it goes. `w` widens it like any other widget.
 *
 * `frame: true` stands the meter on a ground of its own with rounded corners,
 * its contents inset from it, which sets it apart from what is beside it.
 */
export function meter(
    bus = 0,
    options: WidgetOptions & {
        rate?: "audio" | "control";
        channels?: number;
        scale?: "db" | "linear";
        floorDb?: number;
        bits?: number;
        hold?: number;
        decay?: number;
        clip?: number;
        source?: string | number;
        ruler?: boolean | "left" | "right";
        readout?: boolean;
        reading?: boolean;
        peak?: "sample" | "true";
        min?: number | Param;
        max?: number | Param;
        origin?: "top" | "bottom";
        zones?: boolean | Array<[number, string] | [number, string, "step" | "lin" | number]>;
        /**
         * `"figure"` writes the level and draws no column: one line, the
         * `label` at its left and the reading at its right, in the colour of
         * its zone where `zones` lists them.
         */
        view?: "columns" | "figure";
        frame?: boolean;
        label?: string;
    } = {},
): View {
    const {
        rate = "audio",
        channels,
        scale,
        floorDb,
        bits,
        hold,
        decay,
        clip,
        source,
        ruler,
        readout,
        reading,
        peak,
        min,
        max,
        origin,
        zones,
        view: look,
        frame,
        label: text,
        ...rest
    } = options;
    if (look !== undefined && !["columns", "figure"].includes(look)) {
        throw new Error(`unknown meter view '${String(look)}'; use "columns" or "figure"`);
    }
    return node("meter", {
        ...rest,
        bus,
        rate,
        ...drop([
            ["channels", channels],
            ["scale", scale],
            ["floor_db", floorDb],
            ["bits", bits],
            ["hold", hold],
            ["decay", decay],
            ["clip", clip],
            ["source", source === undefined ? undefined : String(source)],
            ["ruler", strip(ruler)],
            ["readout", flag(readout)],
            ["reading", flag(reading)],
            ["peak", peak],
            ["min", min],
            ["max", max],
            ["origin", origin],
            ["view", look],
            ["frame", flag(frame)],
            [
                "zones",
                typeof zones === "boolean"
                    ? flag(zones)
                    : zones?.map((stop) => [...stop]),
            ],
            ["label", text],
        ]),
    });
}

/**
 * A time-domain `scope` over `channels` **adjacent** buses starting at `bus`
 * (bus 0 is the first hardware output), in one of two rates.
 *
 * At `rate` `"audio"` (the default) it is a real **oscilloscope**: a `windowMs`
 * display window of each bus's samples, aligned on a rising crossing of
 * `trigger` found in the first channel, so a periodic signal draws a stable
 * trace and the channels keep their true relative phase. Naming the bus is all
 * a script does -- the GUI host has the server record it and stops when nothing
 * draws it. At `"control"` it plots the control buses' recent history instead,
 * one sample per frame tick. `hold` freezes the trace.
 */
export function scope(
    bus = 0,
    options: WidgetOptions & {
        rate?: "audio" | "control";
        channels?: number;
        overlay?: boolean;
        windowMs?: number;
        trigger?: number;
        hold?: boolean;
        min?: number | Param;
        max?: number | Param;
        /**
         * The **loudness** layer's own scale, for the `momentary` and `short`
         * measures: `loudnessTarget` is the line the curve is read against and
         * the zero of the scale (-23 LUFS, EBU R 128's programme loudness, by
         * default), `loudnessScale` how far over it the scale reaches in LU (9,
         * EBU Tech 3341's default scale, or 18; the bottom is twice that under
         * the target), `loudnessRuler` draws the layer's own LU ruler on the
         * right of the body, and `loudnessStats` writes the numbers over the
         * picture -- the integrated loudness, the range, the true peak and the
         * ratio between the last two, over the selection where there is one.
         * A loudness layer needs `sampleRate` to mean anything, since its
         * windows are counted in samples.
         */
        loudnessTarget?: number;
        /** How far over the target the LU scale reaches (see `loudnessTarget`). */
        loudnessScale?: number;
        /** Draw the layer's own LU ruler (see `loudnessTarget`). */
        loudnessRuler?: boolean;
        /** Write the loudness numbers over the picture (see `loudnessTarget`). */
        loudnessStats?: boolean;

        /**
         * The x ruler (ms of the window) and the y ruler (value): shown by
         * default on the audio-rate form, hidden with `false` or `"off"`.
         */
        ruler?: boolean | string;
        rulerY?: boolean | string;
        /** The layer stack the columns are drawn as -- see {@link signal}. */
        layers?: SignalLayers;
        /** The same prop under its older name. */
        measure?: string;
        label?: string;
        /**
         * The axis pair written the long way, merged over the flat chrome
         * options per axis (what it names wins).
         */
        axes?: AxisPair;
    } = {},
): View {
    const {
        rate = "audio", channels, overlay, windowMs, trigger, hold, min, max,
        ruler, rulerY, layers, measure, label: text, axes: pair,
        loudnessTarget, loudnessScale, loudnessRuler, loudnessStats, ...rest
    } = options;
    return node("signal", {
        ...rest,
        bus,
        rate,
        view: "trace",
        ...axes(
            drop([["unit", strip(ruler)]]),
            drop([["unit", strip(rulerY)], ["min", min], ["max", max]]),
            pair,
        ),
        ...drop([
            ["channels", channels],
            ["overlay", flag(overlay)],
            ["window_ms", windowMs],
            ["trigger", trigger],
            ["hold", flag(hold)],
            ["layers", layers],
            ["measure", measure],
            ["loudness_target", loudnessTarget],
            ["loudness_scale", loudnessScale],
            ["loudness_ruler", flag(loudnessRuler)],
            ["loudness_stats", flag(loudnessStats)],
            ["label", text],
        ]),
    });
}

/**
 * A `phasescope` (goniometer) of the stereo pair `bus` (left) and `bus + 1`
 * (right) -- the adjacent-channel layout the whole family uses -- drawn as the
 * 45-degree Lissajous figure: vertical is the mid, horizontal the side, so
 * mono reads as a vertical line, anti-phase as horizontal, the left alone leans
 * up to the left and the right alone up to the right. Each pair fades off the
 * trail in `windowMs` (default 100 ms, at most two seconds; what is older than
 * the newest 4800 pairs is drawn as separate points) and a correlation read-out (Pearson's r over the last 0.6 s, whatever the trail)
 * sits under the field. `hold` freezes both. Audio rate only.
 */
export function phasescope(
    bus = 0,
    options: WidgetOptions & {
        windowMs?: number;
        hold?: boolean;
        label?: string;
    } = {},
): View {
    const { windowMs, hold, label: text, ...rest } = options;
    return node("signal", {
        ...rest,
        bus,
        view: "phase",
        ...drop([
            ["window_ms", windowMs],
            ["hold", flag(hold)],
            ["label", text],
        ]),
    });
}

/** One band of an equalizer, as a `spectrum` draws it (its `bands`). */
export interface SpectrumBand {
    name: string;
    /** Its frequency, in Hz. */
    freq: number;
    /** Its gain, in dB. */
    gain?: number;
    /** Its width, in `unit`. */
    width?: number;
    /** What `width` is said in: `"q"` by default. */
    unit?: "q" | "rq" | "octaves" | "rs";
    /** `"peak"` by default. */
    shape?:
        | "peak" | "low_shelf" | "high_shelf" | "low_pass" | "high_pass"
        | "band_pass" | "notch" | "mid";
    /** Whether it does anything (it does by default). */
    on?: boolean;
    /** The ends its frequency is held to. */
    freq_range?: [number, number];
    gain_range?: [number, number];
    width_range?: [number, number];
}

/**
 * A live `spectrum` (spectroscope): one forward FFT per frame over the newest
 * window of each of `channels` **adjacent** audio buses starting at `bus`, one
 * magnitude curve per channel. `averaging` (0..1) smooths each bin and
 * `peakHold` overlays a decaying peak trace; `freqScale` is the spectrogram's
 * set. Audio rate only.
 *
 * `navigable` turns the **frequency axis** into one you can move: drag it to
 * pan, wheel over it to zoom under the cursor, `R` to see all of it again. It
 * needs no history behind it -- unlike a live time axis, every bin is there
 * every frame -- so it is one window the view carries alone, in normalized
 * units over `[0, Nyquist]`: `viewStart`/`viewLen` (`0, 1` = the whole axis),
 * live via `GuiHost.set` and reported as a `"view_x"` event. It is off by
 * default; without it this is the watching spectroscope it has always been.
 *
 * `bands` draws an **equalizer's curve** over the spectrum, with a point per
 * band that a hand drags: across is its frequency, up and down its gain, and
 * the wheel over it its width. What a hand moved is reported as `"band"`, the
 * band's name and each part that moved with its value: `"band", "low", "freq",
 * 180.0, "gain", -3.0`. The strip on the left then rules the gain, `bandRange`
 * dB each way from zero (24 by default), and a `bus` of `-1` draws the curve
 * with nothing behind it.
 */
export function spectrum(
    bus = 0,
    options: WidgetOptions & {
        channels?: number;
        fftSize?: number;
        dbFloor?: number;
        dbCeil?: number;
        freqScale?: string;
        /** The legacy boolean alias of `freqScale`: log against linear. */
        logFreq?: boolean;
        averaging?: number;
        peakHold?: boolean;
        /** Whether the frequency axis zooms and pans (off by default). */
        navigable?: boolean;
        /** An equalizer's bands, drawn and moved over the spectrum. */
        bands?: SpectrumBand[];
        /** How far the bands' gains are ruled each way from zero, in dB. */
        bandRange?: number;
        /** The visible slice of the frequency axis, normalized (`0, 1` = all). */
        viewStart?: number | Param;
        viewLen?: number | Param;
        ruler?: boolean | string;
        rulerY?: boolean | string;
        label?: string;
        /**
         * The axis pair written the long way, merged over the flat chrome
         * options per axis (what it names wins).
         */
        axes?: AxisPair;
    } = {},
): View {
    const {
        channels, fftSize, dbFloor, dbCeil, freqScale, logFreq, averaging,
        peakHold, navigable, bands, bandRange, viewStart, viewLen, ruler, rulerY,
        label: text, axes: pair, ...rest
    } = options;
    return node("signal", {
        ...rest,
        bus,
        view: "spectrum",
        ...axes(
            drop([
                ["unit", strip(ruler)],
                ["start", viewStart],
                ["len", viewLen],
            ]),
            drop([["unit", strip(rulerY)]]),
            pair,
        ),
        ...drop([
            ["channels", channels],
            ["fft_size", fftSize],
            ["db_floor", dbFloor],
            ["db_ceil", dbCeil],
            ["freq_scale", freqScale],
            ["log_freq", flag(logFreq)],
            ["averaging", averaging],
            ["peak_hold", flag(peakHold)],
            ["navigable", flag(navigable)],
            ["bands", bands],
            ["band_range", bandRange],
            ["label", text],
        ]),
    });
}

/**
 * A live `nodetree` view of the audio server's node tree rooted at `group`
 * (default the root group). The host mirrors the server's tree over its
 * client leg, so creations, deaths and `/node_set` edits show live. `controls`
 * (default true) shows each synth's control name/value pairs. Read-only.
 */
export function nodetree(
    options: WidgetOptions & { group?: number; controls?: boolean; label?: string } = {},
): View {
    const { group = 0, controls, label: text, ...rest } = options;
    return node("nodes", {
        ...rest,
        group,
        ...drop([["controls", flag(controls)], ["label", text]]),
    });
}

// ---- the editors ----

/**
 * A drawable `bpf` break-point function -- the envelope editor.
 *
 * Break-points `(time, value)` plus a per-segment shape using the server's
 * own envelope shape numbers, evaluated host-side through the same shared
 * math its `EnvGen` plays -- what you draw is what you hear. `points` takes
 * either the flat wire quads `[t, v, shape, curve, ...]` or a list of
 * `[time, value]` / `[time, value, curve]` tuples whose curve is an `Env`
 * shape name or a numeric curvature (see `envToPoints`/`pointsToEnv` for the
 * `Env` round trip). Editing flows back as `"points"` with the flat list.
 *
 * The widget is general on purpose (the automation-lane shape): values live
 * in `[min, max]` -- unipolar, bipolar or any parameter span -- and `exp` gives
 * a frequency-like range a geometric display scale.
 *
 * It is a **view** as well as a picture. Given an axis pair it draws its own
 * field with a time strip under it and a value strip left of it
 * (`axes: { y: { unit: "value" } }` is the plain 1-2-5 ladder a parameter's
 * values want, as against the amplitude ones), and it joins the navigation
 * group `link` names -- so a curve stacked with a {@link timeruler} shares
 * that ruler's window and gutter, and the ruler rules the curve. Both strips
 * default **off**, so a bare `bpf` is the bare envelope it has always been.
 */
export function bpf(
    options: WidgetOptions & {
        points?: PointSpec | Source | Param;
        min?: number | Param;
        max?: number | Param;
        duration?: number;
        exp?: boolean;
        /**
         * The law the values are read by, by a control's names: `"fader"`
         * reads a gain from 0 up as a {@link slider}'s fader, in decibels.
         */
        warp?: "linear" | "exp" | "fader";
        label?: string;
        /**
         * The axis pair written the long way, merged over the flat chrome
         * options per axis (what it names wins).
         */
        axes?: AxisPair;
    } = {},
): View {
    const {
        points, min, max, duration, exp, warp, label: text, axes: pair, ...rest
    } = options;
    if (points instanceof Param) points.writtenAs((v) => flatPoints(v as PointSpec));
    return node("curve", {
        ...rest,
        ...axes({}, drop([["min", min], ["max", max]]), pair),
        ...drop([
            ["points", points instanceof Param ? points : held(points, flatPoints)],
            ["duration", duration],
            ["exp", flag(exp)],
            ["warp", warp],
            ["label", text],
        ]),
    });
}

/**
 * The playable `piano` virtual keyboard: keys with real piano proportions,
 * resizing freely with the widget.
 *
 * `min`/`max` are the visible MIDI range (default 36-96; `min` snaps down to
 * a white key), `activeMin`/`activeMax` the mapped range (keys outside draw
 * grayed and are inert), and the `overview` strip pans and zooms the window:
 * drag it to pan, drag an edge of it or wheel over it to zoom, press outside
 * it to go there (`pan: false` freezes all navigation). Playing emits **MIDI-shaped**
 * `"note" pitch velocity state channel` events; setting `voice` to a def name
 * instead has the *host* manage one server voice per held key, so the
 * keyboard plays with no script in the loop.
 */
export function piano(
    options: WidgetOptions & {
        min?: number;
        max?: number;
        activeMin?: number;
        activeMax?: number;
        pan?: boolean;
        overview?: boolean;
        velocity?: number;
        channel?: number;
        voice?: string;
        /** Extra `[name, value]` control pairs for the host's `/synth_new`. */
        voiceArgs?: readonly (readonly [string, number])[];
        label?: string;
    } = {},
): View {
    const {
        min, max, activeMin, activeMax, pan, overview, velocity, channel,
        voice, voiceArgs, label: text, ...rest
    } = options;
    return node("keys", {
        ...rest,
        ...drop([
            ["min", min],
            ["max", max],
            ["active_min", activeMin],
            ["active_max", activeMax],
            ["pan", flag(pan)],
            ["overview", flag(overview)],
            ["velocity", velocity],
            ["channel", channel],
            ["voice", voice],
            ["voice_args", voiceArgs?.flatMap(([n, v]) => [n, v])],
            ["label", text],
        ]),
    });
}

/**
 * A free-standing **time ruler**: the shared axis drawn as a strip the document
 * places -- a DAW's ruler above its tracks.
 *
 * A view's own `ruler` is reserved out of *that view's* height, so ruling a
 * stack of views means picking one to carry it and to pay for it, and the strip
 * then sits wherever that view sits. This widget owns its box instead: put it
 * above the views and none of them loses a pixel.
 *
 * It reads the axis of the group named by `link`; with **no** `link` it joins
 * the window's lanes on its own, since a free-standing ruler exists to rule
 * them --
 * and its ticks are indented by the **group's** gutter -- the widest any member
 * asks for -- so they stand over the samples they label.
 *
 * **The ruler is where the time range is swept.** Two selections live at once
 * over a stack of lanes or a roll -- the **data** one (the clips, the boxes, the
 * notes a rectangle covered: what gets edited) and the **time range** (a span
 * the group keeps, drawn as a band, looped by the transport: what gets played)
 * -- and they are told apart by where the gesture began, not by a mode: the body
 * sweeps the first, the ruler the second. So a **drag scrolls** the axis,
 * **Shift+drag sweeps the range**, the wheel zooms, and a **click places the
 * position cursor** -- a drag that never left the slop is where the hand
 * pointed. The slack of a stack places it too; what never does is a click *on*
 * something, which is that thing's. On a signal the
 * range is not a second thing: the frames and the span are one selection there,
 * so the ruler is another hand onto the one the view already has. And a lane's
 * own `ruler`, a roll's and a signal's are **strips** rather than widgets -- the
 * press lands on the view -- so the table is read from where the press landed:
 * the bottom of a view that has a ruler answers with the ruler's table, whoever
 * drew it.
 * `h` is this one's thickness in logical pixels; left out, it is the host's:
 * the row of its ticks and a lane for each kind its axis states (markers,
 * spans), even as an empty list.
 */
export function timeruler(
    options: TimelineOptions & {
        /** A theme group over the strip. */
        theme?: Record<string, string>;
        /**
         * **Which side its content is on**, so the ticks and numbers hug that
         * edge and a tick touches the pixels it names: `"down"` (the default
         * here -- a ruler placed above the lanes draws along its bottom) or
         * `"up"` for one placed below them. A strip a view reserves under its
         * own body is always `"up"`, and nothing has to say so.
         */
        dir?: string;
    } = {},
): View {
    const { h, theme, dir, ...timeline } = options;
    return node("field", {
        ...timelineProps(timeline, {}, drop([["dir", dir]])),
        ...drop([
            ["h", h],
            ["theme", theme],
        ]),
    });
}

/**
 * A free-standing **value ruler**: the vertical of the view whose id is
 * `rules`, drawn as a strip the document places beside it -- the time ruler
 * ({@link timeruler}) turned on its side.
 *
 * The view keeps its own unit, window and rows -- amplitude, decibels or
 * hertz, zoomed or not, one row per channel, the folded ones named -- and the
 * ruler draws them, at the heights of the view's rows, wherever it stands: a
 * tick and the sample it names agree to the pixel. Name a `pane` and it rules
 * the body in hand, as the pane's own strip does. Its secondary button opens
 * `item_menu` where it is given one, a menu of the window's verbs as a
 * `waveform`'s is, and not the view's. The view beside it should
 * keep no strip of its own: `axes: { y: { strip: false } }` on the view, as
 * `strip` on its `x` axis does under a `timeruler`.
 *
 * **It is the view's vertical to the hand**: a drag on it pans the view's
 * vertical window, the wheel zooms it, and a press on a folded channel's name
 * unfolds it -- the gestures of the view's own strip.
 *
 * Its width is fixed and its labels shrink to fit it, so a zoom never moves
 * the view beside it; give it a `weight` to stand as tall as the view.
 */
export function valueruler(
    rules: number,
    options: WidgetOptions & {
        /**
         * **Which side its view is on**, so the marks hug that edge: `"left"`
         * for a ruler standing on the view's right, `"right"` (the default,
         * where a view's own strip stands) for one on its left.
         */
        dir?: string;
        /** A theme group over the strip. */
        theme?: Record<string, string>;
        /** The color of its marks and labels. */
        color?: string;
    } = {},
): View {
    const { dir, theme, color, ...rest } = options;
    return node("field", {
        ...rest,
        axes: { y: { rules, ...drop([["dir", dir]]) } },
        ...drop([
            ["theme", theme],
            ["color", color],
        ]),
    });
}

/**
 * The **overview** of the view whose id is `overviews`: a strip that shows
 * everything on that view's time axis, with a rectangle over the part the
 * view shows.
 *
 * The view draws itself into it in small: a take its envelope, a `multitrack`
 * its boxes, a thin row per track in their colors, a `pianoroll` its notes.
 * Name a `pane` and every body of it is drawn.
 *
 * **The rectangle is the view's window to the hand**: dragging it scrolls,
 * dragging an edge of it zooms, a press outside it goes there, and the wheel
 * zooms about the place under the pointer (with Shift it scrolls). Everything
 * on the view's `link` moves with it, and the view reports it as its own
 * `"view" start len`.
 *
 * It is two rows of a ruler tall unless `h` says otherwise, and stands over the
 * view's body, as wide as it: nothing of it is over the headers of the tracks
 * or a roll's keys.
 */
export function overview(
    overviews: number,
    options: WidgetOptions & {
        /** Its height, in logical pixels. */
        h?: number;
        /** A theme group over the strip. */
        theme?: Record<string, string>;
    } = {},
): View {
    const { h, theme, ...rest } = options;
    return node("field", {
        ...rest,
        axes: { x: { overviews } },
        ...drop([
            ["h", h],
            ["theme", theme],
        ]),
    });
}

/**
 * An engraved music-notation `score` page. The host is only the renderer: it
 * fits the engraved page into the widget and tessellates its primitives.
 *
 * `displayList` is the semantic engraving -- `vb` (the page-unit viewBox),
 * `glyphs` (the SMuFL outline table), `prims` (the placed primitives),
 * `cursors` (the engraved timemap) and `step` (page units per diatonic step)
 * -- which a client produces from its own score. A click emits `"element"`
 * with the primitive's `xml:id`; `editable` turns on the drag that emits
 * `"transpose" id position` -- the diatonic staff position the note *reaches*,
 * from its staff's top line, positive upward -- a *request* the driver applies
 * and answers with a re-engraved page. The position is absolute rather than a
 * displacement, so a resend cannot move the note twice and a page re-engraved
 * under the gesture needs no rebasing.
 *
 * `entry` puts the page in **note entry**, a mode, and its own flag rather
 * than a second meaning for `editable` because it takes over the page's every
 * press. In it a plain press on a staff -- a line, a space, a note or a rest --
 * emits `"enter" <xml:id> <position> <staff>`: the sounding element whose
 * column the press fell in (empty on a staff with nothing on it), the staff
 * position, and which staff from the top of its system. It selects nothing and
 * never drags; a press with Ctrl or Shift still selects. The host names a place
 * and nothing more: a staff position is not a pitch until something knows the
 * clef and the key, and a duration is a choice nobody made by clicking --
 * `notation.enter` turns the three into an operation. `editCursor` draws where
 * note entry writes next.
 *
 * The playback cursor works exactly as a timeline view's:
 * `playheadAt` anchors it to the engine clock, `playhead` is a static time in
 * milliseconds.
 */
export function score(
    options: WidgetOptions & {
        displayList?: Record<string, unknown> | Source;
        playhead?: number;
        playheadAt?: number;
        /** The loop region the sweeping cursor wraps inside, in ms. */
        playheadLoopStart?: number;
        playheadLoopLen?: number;
        sampleRate?: number;
        selected?: string;
        editable?: boolean;
        entry?: boolean;
        /** Where note entry writes next, as the driver keeps it; `""` is none. */
        editCursor?: EditCursor | "";
    } = {},
): View {
    const {
        displayList, playhead, playheadAt, playheadLoopStart, playheadLoopLen,
        sampleRate, selected, editable, entry, editCursor, ...rest
    } = options;
    return node("score", {
        ...rest,
        ...drop([
            ["playhead", playhead],
            ["playhead_at", playheadAt],
            ["playhead_loop_start", playheadLoopStart],
            ["playhead_loop_len", playheadLoopLen],
            ["sample_rate", sampleRate],
            ["selected", selected],
            ["editable", editable],
            ["entry", entry],
            ["edit_cursor", editCursor === undefined ? undefined : editCursor],
        ]),
        // A source goes in as itself and `node` expands it into the five;
        // anything else is expanded here.
        ...(displayList instanceof Source
            ? { display_list: displayList }
            : scoreProps(displayList ?? {})),
    });
}

/**
 * Where a `score`'s note entry writes next: `at` names an element whose column
 * it covers on staff `staff` of its system, `end` stands just past it --
 * where a voice that has run out goes on --, and `into` stands that share (0
 * to 1) of the way from it to what is drawn next, a time inside a long rest.
 */
export interface EditCursor {
    at: string;
    staff?: number;
    end?: boolean;
    into?: number;
}

/**
 * A `patch` **patcher**: a directed, typed signal graph drawn as boxes with
 * inlets on top and outlets on the bottom, and a **cord** per `outlet ->
 * inlet` connection. The buses are not drawn -- a cord *is* a bus.
 *
 * `boxes` and `cords` are the widget's split schema: each box is
 * `{def, inlets, outlets, x?, y?}` (a port is a bare name for audio, or
 * `{name, rate}`), and `cords` is the flat `[fromBox, outlet, toBox, inlet,
 * ...]` list of indices. Dragging a box flows back as `"move"`, and dragging an
 * outlet onto an inlet as `"wire"` -- the driver owns the geometry and the
 * graph, and re-renders.
 */
export function patch(
    options: WidgetOptions & {
        boxes?: readonly unknown[] | Source;
        cords?: readonly number[] | Source;
        label?: string;
    } = {},
): View {
    const { boxes, cords, label: text, ...rest } = options;
    return node("plane", {
        ...rest,
        ...drop([
            ["boxes", held(boxes, (v) => [...v])],
            ["cords", held(cords, flatCords)],
            ["label", text],
        ]),
    });
}

/**
 * A `canvas` running a script-supplied WGSL shader over the widget area --
 * custom visuals.
 *
 * `shader` is the body of a `shade` function the host wraps and runs:
 * `fn shade(uv: vec2<f32>, frag: vec4<f32>) -> vec4<f32>`. Inside it the host
 * exposes `u.resolution`, `u.time` and `u.params` -- four values driven either
 * from the script (`set(id, { param0: ... })` lands in `u.params.x`) or from a
 * control bus per slot (`buses`), read every frame, so a shader animates from
 * OSC parameters and from live server audio at once.
 */
export function canvas(
    shader?: string,
    options: WidgetOptions & {
        params?: readonly number[];
        buses?: readonly number[];
        label?: string;
    } = {},
): View {
    const { params, buses, label: text, ...rest } = options;
    return node("canvas", {
        ...rest,
        ...drop([
            ["shader", shader],
            ["params", params === undefined ? undefined : [...params]],
            ["buses", buses === undefined ? undefined : buses.map((b) => Math.trunc(b))],
            ["label", text],
        ]),
    });
}

// ---- the shared prop groups ----

/**
 * A `tempoMap` option as the wire carries it: the JSON breakpoint list a
 * {@link TempoMap} writes with `dump`. A map or that string are both accepted,
 * because a script has one and a stored def has the other.
 */
function tempoMapProp(map: TempoMap | string | undefined): string | undefined {
    if (map === undefined || typeof map === "string") return map;
    return map.dump();
}

/** The timeline chrome (and the generic options riding with it) as wire props. */
function timelineProps(options: TimelineOptions, y: Props = {}, x: Props = {}): Props {
    const {
        ruler, sampleRate, tempo, tempoMap, beatAt, quant, selStart, selLen,
        selMin, selMax, selMask, markers, cursor,
        playheadAt, playhead, playheadLoopStart, playheadLoopLen,
        yStart, yLen, link, autofit, axes: pair, ...rest
    } = options;
    return {
        ...rest,
        ...axes(
            {
                ...drop([
                    ["unit", ruler],
                    ["sample_rate", sampleRate],
                    ["tempo", tempo],
                    ["tempo_map", tempoMapProp(tempoMap)],
                    ["beat_at", beatAt],
                    ["quant", quant],
                    ["sel_start", selStart],
                    ["sel_len", selLen],
                    ["playhead_at", playheadAt],
                    ["playhead", playhead],
                    ["cursor", cursor],
                    ["playhead_loop_start", playheadLoopStart],
                    ["playhead_loop_len", playheadLoopLen],
                    ["link", link],
                    ["autofit", autofit],
                    ["markers", markers === undefined ? undefined : flatMarkers(markers)],
                ]),
                ...x,
            },
            {
                ...drop([
                    ["start", yStart],
                    ["len", yLen],
                    ["sel_min", selMin],
                    ["sel_max", selMax],
                    ["sel_mask", typeof selMask === "object" ? JSON.stringify(selMask) : selMask],
                ]),
                ...y,
            },
            pair,
        ),
    };
}

/**
 * The model's names for the three elements the catalog named after the thing
 * they show rather than for what they are: a break-point envelope is a
 * **curve**, the server's graph **nodes** and a keyboard **keys**. The same
 * builder under both names.
 */
export const curve = bpf;
export const nodes = nodetree;
export const keys = piano;

/** A heavy view's data source as wire props. */
function sourceProps(options: Pick<SourceOptions,
    "cache" | "path" | "buffer" | "data" | "blob" | "channels"> & SegmentsOptions): Props {
    const { cache, path, buffer, data, blob, channels, segments } = options;
    return drop([
        ["cache", cache],
        ["path", path],
        ["buffer", buffer],
        ["segments", segments],
        // A `Source` and `KEEP` pass through untouched -- `node` expands a
        // source into the carrier it picked, and a keep is a word about the
        // host's own copy; anything else is read into an array here.
        [
            "data",
            data === undefined || data === KEEP || data instanceof Source ? data : [...data],
        ],
        ["blob", blob],
        ["channels", channels],
    ]);
}

// ---- the flat wire forms ----

/**
 * Break-points: either the flat wire quads `[t, v, shape, curve, ...]` or
 * `[time, value]` / `[time, value, curve]` tuples.
 */
export type PointSpec =
    | readonly number[]
    | readonly (readonly [number, number] | readonly [number, number, Curve])[];

/** Notes: `[start, dur, pitch]`, optionally with `velocity` and `channel`. */
export type NoteSpec = readonly (readonly number[])[];

/** OSC markers: `[time, label]` pairs, or a bare `time`. */
export type OscMarkSpec = readonly (number | readonly [number] | readonly [number, string])[];

/**
 * A `points` argument as the flat quad list: a flat list is validated (whole
 * quads, shapes truncated to ints), tuples become `t, v, shape, curve` with
 * the shape resolved like an `Env` curve spec (linear by default).
 */
function flatPoints(points: PointSpec): number[] {
    const list = [...points];
    if (list.length === 0) return [];
    if (typeof list[0] === "number") {
        const flat = list as number[];
        if (flat.length % 4 !== 0) {
            throw new TypeError("a flat points list must be [t, v, shape, curve, ...] quads");
        }
        return flat.map((x, i) => (i % 4 === 2 ? Math.trunc(x) : x));
    }
    const out: number[] = [];
    for (const point of list as readonly (readonly [number, number, Curve?])[]) {
        const [shape, curve] =
            point.length > 2 ? resolveCurve(point[2] as Curve) : [1, 0.0];
        out.push(point[0], point[1], shape, curve);
    }
    return out;
}

/**
 * A `notes` argument as the flat quintuples `start dur pitch velocity
 * channel` (the canonical form the host reads for both the `pianoroll` and a
 * `clip`'s roll). A missing velocity defaults to 100, a missing channel to 0.
 */
function flatNotes(notes: NoteSpec): number[] {
    const out: number[] = [];
    for (const note of notes) {
        out.push(
            note[0]!,
            note[1]!,
            note[2]!,
            note.length > 3 ? Math.trunc(note[3]!) : 100,
            note.length > 4 ? Math.trunc(note[4]!) : 0,
        );
    }
    return out;
}

/** A patcher's `cords` as the flat `[fromBox, outlet, toBox, inlet, ...]` ints. */
function flatCords(cords: readonly number[]): number[] {
    return cords.map((n) => Math.trunc(n));
}

/**
 * The keys of an engraved page the host reads: everything the engraving walk
 * produced except `notes`, which is the client's own layer. One list, read by
 * the definition, by a live `displayList` replacement (`pageJson`) and by a
 * source's expansion, so a key the walk adds reaches the host by every path or
 * by none.
 */
export const SCORE_PAGE = [
    "vb",
    "glyphs",
    "prims",
    "cursors",
    "step",
    "elements",
    "systems",
    "kinds",
] as const;

/**
 * An engraved page as the props a **definition** carries it in: the wire spells
 * a `score`'s drawing as one key per part of the display list
 * ({@link SCORE_PAGE}), and `GuiHost.set` spells the same page as the one
 * `display_list`.
 *
 * Three of them are not drawing layers but what the engraving walk knows and a
 * renderer cannot re-derive -- to the host an id is an id, and a staff's lines
 * carry the staff's: `elements`, the ids that name a **sounding element**, which
 * lets a press on blank paper say which element it fell after; `systems`, which
 * tells a grand staff from two systems; and `kinds`, what each id is, which
 * decides what a hand may do to it.
 */
function scoreProps(displayList: Record<string, unknown>): Props {
    const dl = displayList ?? {};
    return drop(SCORE_PAGE.map((key) => [key, dl[key]]));
}

/**
 * The {@link STRUCTURE_PROPS}, each with how a value of it normalizes to the
 * props a definition carries and the node keys that expansion occupies (all but
 * the engraved page write the prop they are named by).
 */
const STRUCTURES: Record<string, { props: (v: unknown) => Props; slots: readonly string[] }> = {
    points: { props: (v) => ({ points: flatPoints(v as PointSpec) }), slots: ["points"] },
    notes: { props: (v) => ({ notes: flatNotes(v as NoteSpec) }), slots: ["notes"] },
    osc: { props: (v) => ({ osc: flatOsc(v as OscMarkSpec) }), slots: ["osc"] },
    boxes: { props: (v) => ({ boxes: [...(v as readonly unknown[])] }), slots: ["boxes"] },
    cords: { props: (v) => ({ cords: flatCords(v as readonly number[]) }), slots: ["cords"] },
    display_list: {
        props: (v) => scoreProps(v as Record<string, unknown>),
        slots: SCORE_PAGE,
    },
};

/**
 * A structure argument as it goes into the node: a {@link Source} passes
 * through untouched (`node` expands it into the props it carries), anything
 * else is normalized here -- the same call the source would have made.
 */
function held<T>(value: T | Source | undefined, flatten: (v: T) => unknown): unknown {
    if (value === undefined || value instanceof Source) return value;
    return flatten(value);
}

/**
 * A `markers` argument: `[time, label, color]`, `[time, label]` or a bare
 * `time` per marker -- the label and the colour both optional.
 */
export type MarkerSpec = readonly (
    | number
    | readonly [number]
    | readonly [number, string]
    | readonly [number, string, string]
)[];

/** What {@link scoreView} takes past the page itself. */
export interface ScoreViewOptions {
    /** Name the two widgets by hand; left out, the host assigns them. */
    scrollId?: number;
    scoreId?: number;
    /** Tags the inner `score` so a driver can address it by name. */
    name?: string;
    /** Tags the `scroll`, so a driver can grow its content with the page. */
    scrollName?: string;
    /** The content width, in the host's units. */
    width?: number;
    /** Cursor-anchored zoom, which also decides the pan axes. */
    zoom?: boolean;
    /** The rate the playback cursor reads the engine clock through. */
    sampleRate?: number;
    /** Opt the page into pitch editing. */
    editable?: boolean;
    /** Put the page in note entry: a press on a staff reports where it landed. */
    entry?: boolean;
}

/**
 * Wrap an engraved display list in a `scroll` sized to the page, ready to drop
 * into a window. The page is an object, or a {@link Source} holding one so a
 * re-engrave reaches the definition and every window at once
 * (`source(undefined, { displayList })`). The content area is `width` wide and
 * as tall as the page's aspect needs, so a multi-system score scrolls down the
 * systems.
 *
 * `zoom` enables cursor-anchored zoom to read a dense passage, and it also
 * decides the pan axes: **zoomed in, the page is wider than the view**, so x has
 * to pan too (`axis: "both"`); without zoom the page always fits the width and
 * only y can move (`axis: "y"`, a plain vertical scroll view).
 *
 * `editable` opts the page into pitch editing: left off, a drag does nothing and
 * the view is read-only, which is what a plain plot of a score wants; a driver
 * that applies the `"transpose"` round trip passes `editable: true`. `entry`
 * puts it in **note entry**: a press on a staff reports
 * `"enter" <xml:id> <position> <staff>` -- the element whose column it fell in,
 * a place and not a note, since the pitch needs the clef and the key and the
 * duration is nobody's until a driver chooses one.
 *
 * `scrollName` tags the **scroll**, which a driver needs for one thing: the page
 * is drawn to fit the box it is given, so an edit that adds a system would
 * shrink the whole engraving to keep it inside. Growing the box with the page
 * instead keeps the drawn size fixed and lets the scroll do what it is for:
 *
 * ```ts
 * const h = Math.round((width * vb[1]) / vb[0] * 10) / 10;
 * win.widget(name).set({ h });
 * win.widget(scrollName).set({ contentH: h });
 * ```
 *
 * Left out, the view fits whatever it is sent, which is what a page that is
 * never edited wants.
 */
export function scoreView(
    displayList: Record<string, unknown> | Source,
    {
        scrollId,
        scoreId,
        name,
        scrollName,
        width = 1000.0,
        zoom = true,
        sampleRate,
        editable,
        entry,
    }: ScoreViewOptions = {},
): GuiNode {
    // The scroll is sized from the page, so the size has to be readable here
    // whether the page arrived as an object or as a `Source` holding one -- the
    // source's own expansion is what a definition carries.
    const page = displayList instanceof Source ? displayList.props() : displayList;
    const vb = (page.vb as number[] | undefined) ?? [1.0, 1.0];
    const w = vb[0] ?? 1.0;
    const aspect = w ? (vb[1] ?? 1.0) / w : 1.0;
    const height = Math.round(width * aspect * 10) / 10;
    return scroll(
        {
            id: scrollId,
            name: scrollName,
            axis: zoom ? "both" : "y",
            zoom,
            contentW: width,
            contentH: height,
        },
        score({
            id: scoreId,
            name,
            displayList,
            sampleRate,
            editable,
            entry,
            x: 0.0,
            y: 0.0,
            w: width,
            h: height,
        }),
    );
}

/**
 * The **drawing** layers of a display list, as the object a live
 * `host.set(scoreId, { displayList })` takes -- how a re-engraved page replaces
 * the one on screen after an edit, without redefining the window.
 *
 * The same layers the `score` builder sends when it builds the widget, so the
 * widget looks the same either way: the client-side `notes` stay here, and so
 * does the host's own chrome (the playhead and the selection survive the
 * replacement, which is what keeps the edited note selected across the round
 * trip).
 */
export function pageJson(displayList: Page): Record<string, unknown> {
    const out: Record<string, unknown> = {};
    for (const key of SCORE_PAGE) {
        if (key in displayList) out[key] = displayList[key];
    }
    return out;
}

/** A `markers` argument as the flat `time, label, color` triples the host reads. */
function flatMarkers(markers: MarkerSpec): (number | string)[] {
    const out: (number | string)[] = [];
    for (const marker of markers) {
        if (typeof marker === "number") out.push(marker, "", "");
        else {
            out.push(
                marker[0],
                marker.length > 1 ? String(marker[1]) : "",
                marker.length > 2 ? String(marker[2]) : "",
            );
        }
    }
    return out;
}

/** An `osc` argument as the flat `time, label` pairs the host reads. */
function flatOsc(marks: OscMarkSpec): (number | string)[] {
    const out: (number | string)[] = [];
    for (const mark of marks) {
        if (typeof mark === "number") out.push(mark, "");
        else out.push(mark[0], mark.length > 1 ? String(mark[1]) : "");
    }
    return out;
}

// ---- serialization and bulk data ----

/**
 * A GuiDef tree as the JSON string carried in `/gui_def`.
 *
 * The client-only `name` key is stripped from every node: it labels the
 * widget for the host client's name -> handle map and never rides the wire.
 *
 * A {@link param} the tree names is listed at the root, under the id it was
 * given; one with none has an id only once `GuiHost.open` assigns it.
 */
export function toJson(tree: GuiNode): string {
    const listed = new Map<number, Record<string, unknown>>();
    const out = wireForm(tree, listed);
    if (listed.size > 0) {
        out.params = [...(out.params as unknown[] | undefined ?? []), ...listed.values()];
    }
    return JSON.stringify(out);
}

/**
 * A shallow copy of `node` (and its subtree) without the client-only `name`,
 * so serialization never leaks it to the host -- whether or not the tree went
 * through `GuiHost`'s id/name walk -- and with each parameter named by its id,
 * its document in `listed`.
 */
function wireForm(tree: GuiNode, listed: Map<number, Record<string, unknown>>): GuiNode {
    const named = (value: unknown): unknown => {
        if (!(value instanceof Param)) return value;
        if (value.id === null) {
            throw new Error(
                "this tree names a parameter with no id (a `param`, or the page of " +
                    "`tabs` or `pager`), which gets one when the tree is opened -- open " +
                    "or define it rather than serializing it directly, or give the " +
                    "parameter an id",
            );
        }
        listed.set(value.id, value.document(value.id));
        return { param: value.id };
    };
    const out: GuiNode = { type: tree.type };
    for (const [key, value] of Object.entries(tree)) {
        if (key === "axes") out[key] = _namedAxes(value, named);
        else if (key !== "name" && key !== "children") out[key] = named(value);
    }
    if (tree.children && tree.children.length > 0) {
        out.children = tree.children.map((child) => wireForm(child, listed));
    }
    return out;
}

/**
 * Samples packed as a little-endian `f32` blob -- the bulk form a `waveform`
 * reads through `blob`. Flat bytes at the boundary, the rule the rest of the
 * client follows.
 */
export { samplesToBlob };

// ---- the files a widget's `path` and `cache` name ----
//
// A `path` or a `cache` is a file the host reads without OSC, so a take of any
// size reaches it: mapped natively, and in a page read from the page's own
// storage (OPFS), where these write. Under node they write the disk. Each
// answers the path once the file is there.

/** The bytes as a fresh array, which is what the file layer writes. */
function owned(bytes: Uint8Array): Uint8Array<ArrayBuffer> {
    return new Uint8Array(bytes);
}

/**
 * Writes `samples` to `path` as raw little-endian `f32` -- the **local shared
 * resource** a `waveform({ path })` reads. Unlike {@link samplesToBlob}
 * (which rides the `/gui_def` message and so must fit a datagram), a file has
 * no size limit: this is how a multi-megabyte buffer reaches the host without
 * OSC.
 */
export async function samplesToFile(samples: ArrayLike<number>, path: string): Promise<string> {
    await writeFileAt(path, owned(samplesToBlob(samples)));
    return path;
}

/**
 * Builds the peak-pyramid cache for `samples` (the shared core's, so it is
 * byte-identical to the host's own) and writes it to `path` -- the most
 * compact bulk path, read by a `waveform({ cache })`. The host draws the
 * overview without ever loading the raw samples. With `channels` over 1 the
 * samples are interleaved frames and the file is the **multichannel** cache:
 * one resource, a pyramid per channel.
 */
export async function peaksCacheFile(
    samples: ArrayLike<number>,
    path: string,
    { baseBucket = 256, channels = 1 }: { baseBucket?: number; channels?: number } = {},
): Promise<string> {
    const peaks = Peaks.build(samples, { channels, baseBucket });
    try {
        await writeFileAt(path, owned(peaks.toBytes()));
    } finally {
        peaks.free();
    }
    return path;
}

/**
 * Analyzes mono `samples` into the **spectrogram cache** (the shared core's,
 * so it is byte-identical to the host's own analysis) and writes it to `path`
 * -- what a `spectrogram({ cache })` reads. The host draws the take without
 * loading its samples or analyzing them. One channel a file: de-interleave a
 * multichannel take and write one per channel.
 */
export async function spectrogramCacheFile(
    samples: ArrayLike<number>,
    path: string,
    options: StftOptions = {},
): Promise<string> {
    await writeFileAt(path, owned(stftCache(samples, options)));
    return path;
}

/** The peak cache at `path`, read back, or a refusal that names the path. */
async function peaksAt(path: string): Promise<Peaks> {
    const peaks = Peaks.fromBytes(await readFileAt(path));
    if (!peaks) throw new RangeError(`${path} is not a peak cache`);
    return peaks;
}

/**
 * Rewrites the part of the cache at `path` that a **frame span** touched,
 * from `samples` (the whole interleaved buffer as it now stands) -- the
 * owner's half of an edit, so the picture that reads this file follows
 * without the take being summarized again.
 *
 * Throws a `RangeError` when the samples are not the buffer the cache
 * describes, which is a length change and therefore a rebuild
 * ({@link peaksCacheFile}).
 */
export async function peaksCacheUpdateFile(
    path: string,
    samples: ArrayLike<number>,
    start: number,
    frames: number,
): Promise<string> {
    const peaks = await peaksAt(path);
    try {
        if (!peaks.update(samples, start, frames)) {
            throw new RangeError(
                `${path}: the samples are not the buffer this cache describes -- rebuild it`,
            );
        }
        await writeFileAt(path, owned(peaks.toBytes()));
    } finally {
        peaks.free();
    }
    return path;
}

/**
 * Writes the cache of a take **allocated and not yet recorded into** to
 * `path` -- `frames` frames of `channels` channels, every bucket a measured
 * zero. The file a `waveform({ cache })` reads before the recording starts,
 * grown from there by {@link peaksCacheStreamFile}.
 */
export async function peaksCacheEmptyFile(
    path: string,
    frames: number,
    { channels = 1, baseBucket = 256 }: { channels?: number; baseBucket?: number } = {},
): Promise<string> {
    const peaks = Peaks.empty(frames, { channels, baseBucket });
    try {
        await writeFileAt(path, owned(peaks.toBytes()));
    } finally {
        peaks.free();
    }
    return path;
}

/**
 * Folds a `/buffer_stream.reply` report into the cache at `path` -- the
 * listener's half of a recording being drawn, for a client that hears about
 * the samples rather than reading them.
 *
 * `stats` is the reply's blob, or the floats read from it, **bucket-major
 * and channel-minor**: for each bucket of `bucket` frames in order, for each
 * channel, `min`, `max` and mean square. `startFrame` is where the report
 * begins on the buffer's own sample axis. Nothing is measured here -- the
 * writer measured -- so a picture reading this file grows as the take does.
 *
 * Throws a `RangeError` when the report is on another grid than the cache (a
 * different bucket size, a start off a bucket boundary, or a run that does
 * not fit).
 */
export async function peaksCacheStreamFile(
    path: string,
    startFrame: number,
    bucket: number,
    stats: ArrayLike<number> | Uint8Array,
): Promise<string> {
    const peaks = await peaksAt(path);
    try {
        if (!peaks.writeBuckets(startFrame, bucket, stats)) {
            throw new RangeError(`${path}: the report is on another grid than this cache`);
        }
        await writeFileAt(path, owned(peaks.toBytes()));
    } finally {
        peaks.free();
    }
    return path;
}
