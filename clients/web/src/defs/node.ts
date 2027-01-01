// Nodes (synths and groups) and client-side id allocation.
//
// The server's node tree: the root group is id 0; clients allocate positive
// ids. Add actions match the server: head/tail of a group, before/after a
// node, or replace. `Synth` and `Group` hold an id and the server it lives on,
// and own the commands addressed to it: **the constructor creates the node** --
// `new Synth(...)`, `new Group(...)`, `Group.graph(...)` -- and `set`, `map`, `run`
// and `free` drive it. The id pool itself belongs to the `Server`.
//
// `fromId` is the other door: a handle on a node that **already** exists,
// named by an id something else reported (a responder, a tree query, the GUI).
// It sends nothing, and the handle may carry no server -- it then falls back to
// the ambient one, the rule the free `play` follows.
//
// The server is the last thing named here, in the options bag, because a
// session resolves it: `new Synth("blip", { freq: 440 })` reaches the ambient
// session's server, and `{ server }` names another.
//
// (`Node` shadows the DOM's global of the same name inside a module that
// imports it. The name is the one the protocol and every other client use, so
// it stays; reach for `globalThis.Node` in the rare page that needs both.)

import { AllocationError, CommandError } from "../errors.ts";
import { IdSpaces, requireCore } from "../base/core.ts";
import { busIndex } from "./bus.ts";
import type { BusLike } from "./bus.ts";
import { parseNodeInfo } from "./info.ts";
import type { NodeInfo } from "./info.ts";
import { resolveServer } from "./wire.ts";
import type { MsgArg, OscArg } from "../base/osc.ts";
import type { Server } from "./server/index.ts";

export const ROOT_NODE_ID = 0;

/** Where `/synth_new`/`/group_new` places the new node relative to its target. */
export const AddAction = {
    HEAD: 0,
    TAIL: 1,
    BEFORE: 2,
    AFTER: 3,
    REPLACE: 4,
} as const;

export type AddAction = (typeof AddAction)[keyof typeof AddAction];

/** Anything a command can address by node id: a handle or the bare number. */
export type NodeLike = Node | number;

/** The node id behind a handle or a bare number. */
export function nodeId(node: NodeLike): number {
    return typeof node === "number" ? node : node.id;
}

/** Control values as an object or a list of `[name, value]` pairs. */
export type Controls = Record<string, number> | readonly (readonly [string, number])[];

/**
 * Control values flattened into the `name value name value ...` tail every
 * node command takes. Accepts an object or a list of pairs.
 */
export function flattenControls(controls?: Controls): OscArg[] {
    if (!controls) return [];
    const entries = Array.isArray(controls)
        ? (controls as readonly (readonly [string, number])[])
        : Object.entries(controls as Record<string, number>);
    const out: OscArg[] = [];
    for (const [name, value] of entries) out.push(["s", name], ["f", value]);
    return out;
}

/** Where a new node goes, and on which server, for every constructor here. */
export type Placement = {
    /** The node the new one is placed relative to; the root group by default. */
    target?: NodeLike;
    /** Where relative to `target`; the tail of it by default. */
    action?: AddAction;
    /** The server to create it on; the ambient session's by default. */
    server?: Server;
    /**
     * The id of a node that **already exists**, adopted instead of creating
     * one. The door is `fromId`; this is how it reaches the constructor.
     *
     * @internal
     */
    adopt?: number;
};

/** A `Placement` plus the optional label a new group is created with. */
export type GroupOptions = Placement & { name?: string };

/**
 * One entry in the server's node tree, and the commands addressed to it.
 *
 * A node is an integer id on a particular server, and that is all a client
 * holds: the sound, the state and the position in the tree live over there. What
 * this class adds is that the id knows where to go -- `set`, `map`, `run`, `free`
 * and `info` each send one command to the right server without being told which.
 *
 * The tree has two kinds of node and each has its own class: a `Synth` (a running
 * def, making sound) and a `Group` (a container, and the thing you aim other
 * nodes at). Build one of those; `Node` is what they share, and what you get back
 * when something reports a bare id.
 *
 * Order is meaning here. The server processes the tree front to back, so a
 * node's neighbours decide what it can hear: a reverb placed after the voices
 * reads what they wrote, the same reverb placed before them reads last block's
 * silence. That is what the `AddAction` on every constructor controls.
 *
 * The three structural pieces together -- a def to play, a group to hold the
 * voices, and the synths themselves:
 *
 * ```ts
 * import { Group, Server, Synth, SynthDef } from "clausters";
 * import { control, out, sine } from "clausters/defs";
 *
 * const s = await new Server().boot();
 * const d = new SynthDef("beep", out(0, sine(control("freq", 440.0)).mul(0.2)));
 * await d.send(s);
 *
 * const g = new Group({ server: s });              // one place to hold the voices
 * const n = new Synth("beep", { freq: 220.0 }, { target: g, server: s });
 * new Synth("beep", { freq: 330.0 }, { target: g, server: s });
 *
 * n.set({ freq: 440.0 });                          // one voice
 * g.set({ freq: 110.0 });                          // every voice in the group
 * g.free();                                        // and its members with it
 * ```
 */
export class Node {
    /**
     * The node's id on the server. Allocated by the client (the `Server`'s
     * `NodeIdAllocator`), so it is known the moment the command is sent, with
     * no reply to wait for.
     */
    readonly id: number;
    /**
     * The server this node lives on (set by the constructor), so its
     * commands know where to go without being told.
     */
    readonly server?: Server;

    constructor(id: number, server?: Server) {
        this.id = id;
        this.server = server;
    }

    /**
     * This node's server, or the ambient one -- a handle built from a reported
     * id (a responder, the GUI, a tree query) carries none.
     */
    protected srv(): Server {
        return resolveServer(this.server);
    }

    /** Send one native event to this persistent plugin, without a new node.
     * Kinds are note_on, note_off, choke, expression and midi. The source
     * separates ownership, port is a native input ID and note_id identifies
     * a note there. Expressions use IDs 0-6 and native values; MIDI uses bytes.
     * This participates in the current scheduled OSC bundle.
     */
    pluginEvent(event: Record<string, unknown>): this {
        this.srv().sendMsg("/plugin_event", ["i", this.id], JSON.stringify(event));
        return this;
    }

    /**
     * Gives events to this node, one that reads notes -- a `Voices` node or a
     * plugin's (`/node_event`) -- as though they came from the event bus it
     * reads. Each event is an object as `/bus_event` writes one
     * (`{ kind: "note_on", key: 60, velocity: 0.8, note_id: 1 }`), plus what
     * only an event for one node says: `{ kind: "control", control: "cutoff",
     * value: 900, note_id: 1 }` sets a control of that note's voice alone.
     * They go out at the ambient moment, so inside a routine at its logical
     * beat.
     */
    nodeEvent(...events: Record<string, unknown>[]): this {
        const payload = events.length === 1 ? events[0] : events;
        this.srv().sendBundle([["/node_event", ["i", this.id], JSON.stringify(payload)]]);
        return this;
    }

    private async pluginEditor(command: string, payload: number[] = [], timeout = 10.0) {
        const server = this.srv();
        if (server.scoring) throw new CommandError("native plugin editor unavailable in an OSC score");
        return await server.command(command, [this.id, ...payload], timeout);
    }

    /** Open or raise the native editor on the server's machine. Audio continues. */
    async openPluginEditor({ timeout = 10.0 }: { timeout?: number } = {}): Promise<this> {
        await this.pluginEditor("/plugin_openEditor", [], timeout);
        return this;
    }

    /** Close the native editor and release its resources; audio continues. */
    async closePluginEditor({ timeout = 10.0 }: { timeout?: number } = {}): Promise<this> {
        await this.pluginEditor("/plugin_closeEditor", [], timeout);
        return this;
    }

    /** Resize the client area in physical pixels, subject to plugin constraints.
     * Fixed-size and plugin-managed floating editors reject host resizing.
     */
    async resizePluginEditor(width: number, height: number, { timeout = 10.0 }: { timeout?: number } = {}): Promise<this> {
        if (!Number.isInteger(width) || !Number.isInteger(height) || width < 1 || height < 1 || width > 16384 || height > 16384)
            throw new RangeError("invalid plugin editor size");
        await this.pluginEditor("/plugin_resizeEditor", [width, height], timeout);
        return this;
    }

    /** Return the editor's state on the native server, even from a browser client. */
    async queryPluginEditor({ timeout = 10.0 }: { timeout?: number } = {}): Promise<{ open: boolean; width: number; height: number }> {
        const response = await this.pluginEditor("/plugin_queryEditor", [], timeout);
        if (response.args.length !== 3 || response.args[1] !== this.id || typeof response.args[2] !== "string")
            throw new CommandError("invalid /plugin_queryEditor reply");
        return JSON.parse(response.args[2]);
    }

    /** Capture this live plugin's opaque state, independent of its def.
     * The node keeps playing while it is captured, held notes included, and
     * the image becomes its recovery image for `restartPlugin()`.
     * Missing/duplicate state chunks are errors. Live servers only.
     */
    async savePluginState({ timeout = 10.0 }: { timeout?: number } = {}): Promise<Uint8Array> {
        const server = this.srv();
        if (server.scoring) throw new CommandError("live plugin state unavailable in an OSC score");
        const rows = await server.requestBatch("/plugin_saveState", [this.id], {
            reply: "/plugin_saveState.reply", timeout,
        });
        const chunks = new Map<number, Uint8Array>();
        let count: number | undefined;
        for (const row of rows) {
            const [id, index, total, payload] = row.args;
            if (row.args.length !== 4 || id !== this.id || typeof index !== "number"
                || typeof total !== "number" || !Number.isInteger(index) || !Number.isInteger(total)
                || total < 1 || total > 171 || index < 0 || index >= total || chunks.has(index)
                || (count !== undefined && count !== total)
                || !(payload instanceof Uint8Array) || payload.length > 6144) {
                throw new CommandError("invalid /plugin_saveState.reply");
            }
            count = total;
            chunks.set(index, payload);
        }
        if (count === undefined || chunks.size !== count) {
            throw new CommandError("incomplete /plugin_saveState.reply");
        }
        const size = [...chunks.values()].reduce((sum, chunk) => sum + chunk.length, 0);
        if (size > 1024 * 1024) throw new CommandError("plugin state capacity exceeded");
        const state = new Uint8Array(size);
        let offset = 0;
        for (let index = 0; index < count; index++) {
            const chunk = chunks.get(index)!;
            state.set(chunk, offset);
            offset += chunk.length;
        }
        return state;
    }

    /** Load opaque state into this live node, retaining routes and maps.
     * Unmapped parameters take the loaded values. Preparation is silent and
     * the new helper clears held notes. Failure requires `restartPlugin()`.
     */
    async loadPluginState(state: Uint8Array, { timeout = 10.0 }: { timeout?: number } = {}): Promise<this> {
        if (!(state instanceof Uint8Array)) throw new TypeError("plugin state must be Uint8Array");
        if (state.length > 1024 * 1024) throw new RangeError("plugin state capacity exceeded");
        const server = this.srv();
        if (server.scoring) throw new CommandError("live plugin state unavailable in an OSC score");
        await server.command("/plugin_loadState", [this.id, state], timeout);
        return this;
    }

    /** Restart this plugin with a fresh helper, last captured/loaded state and current controls.
     * Held notes and unsaved DSP history are cleared at the block-boundary swap.
     */
    async restartPlugin({ timeout = 10.0 }: { timeout?: number } = {}): Promise<this> {
        await resolveServer(this.server).command("/plugin_restart", [this.id], timeout);
        return this;
    }

    /** Sets controls by name, or GraphDef surface ports. */
    set(controls: Controls): void {
        this.srv().sendMsg("/node_set", ["i", this.id], ...flattenControls(controls));
    }

    /**
     * Sets controls from text (`/node_setText`): `{ cutoff: "880 Hz" }`. A
     * plugin reads its own words for a value (`"Hall"`, `"-6 dB"`); a
     * SynthDef's or a FaustDef's control reads a number, with its unit or
     * without. Text that is no value fails on the server and changes nothing.
     */
    setText(controls: Record<string, string>): void {
        const pairs = Object.entries(controls).flatMap(([name, text]) => [name, String(text)]);
        this.srv().sendMsg("/node_setText", ["i", this.id], ...pairs);
    }

    /**
     * Each control's current value **as text** (`/synth_getText`, which answers
     * with the `/node_setText` that would write it back), by the name or the
     * index it was asked by: the plugin's own words for it, or the number with
     * its unit.
     */
    async getText(...controls: (string | number)[]): Promise<Record<string, string>> {
        const server = this.srv();
        const reply = server.awaitReply(
            (msg) =>
                (msg.addr === "/node_setText" && Number(msg.args[0]) === this.id) ||
                (msg.addr === "/fail" && msg.args[0] === "/synth_getText"),
            undefined,
            `/node_setText for node ${this.id}`,
        );
        const asked = controls.map((c): MsgArg => (typeof c === "number" ? ["i", c] : c));
        server.sendMsg("/synth_getText", ["i", this.id], ...asked);
        const { addr, args } = await reply;
        if (addr === "/fail") throw new CommandError(`/synth_getText failed: ${args.slice(1).join(" ")}`);
        const texts: Record<string, string> = {};
        for (let i = 1; i + 1 < args.length; i += 2) texts[String(args[i])] = String(args[i + 1]);
        return texts;
    }

    /** Maps a control to a bus (`/node_map`, or `/node_mapAudio` for an audio bus). */
    map(name: string, bus: BusLike, { audio = false } = {}): void {
        this.srv().sendMsg(
            audio ? "/node_mapAudio" : "/node_map",
            ["i", this.id],
            name,
            ["i", busIndex(bus)],
        );
    }

    /**
     * This node as the server holds it **right now** (`/node_query` -> `/node_query.reply`):
     * where it sits in the tree, and for a synth its def, its controls, its
     * `/node_map` bindings and the buses it reads and writes.
     *
     * A photograph, not a state: a running envelope or a mapped control moves
     * under the record's feet, so nothing caches it. A node that is gone --
     * freed, or ended by a `doneAction` -- comes back with `exists` false
     * rather than throwing.
     */
    async info(timeout?: number): Promise<NodeInfo> {
        const server = this.srv();
        const reply = server.awaitReply(
            (msg) => msg.addr === "/node_query.reply" && Number(msg.args[0]) === this.id,
            timeout,
            `/node_query.reply for node ${this.id}`,
        );
        server.sendMsg("/node_query", ["i", this.id]);
        return parseNodeInfo((await reply).args);
    }

    /**
     * Sends a typed command to **one UGen instance** inside this synth
     * (`/node_ugenCmd nodeID ugenIndex name args...`); an unrecognized `name` is a
     * no-op on the server.
     */
    uCmd(ugenIndex: number, name: string, ...args: number[]): void {
        this.srv().sendMsg(
            "/node_ugenCmd",
            ["i", this.id],
            ["i", Math.trunc(ugenIndex)],
            name,
            ...args.map((a): OscArg => ["f", a]),
        );
    }

    /**
     * Frees this node now (`/node_free`) -- the way to cut something whose life
     * is long; a GraphDef instance too, private buses included.
     *
     * The id is **not** returned to the registry here: it stays tracked until
     * the server confirms the death with `/node_end` -- releasing at send time
     * could re-hand an id whose node is still alive on the server.
     */
    free(): void {
        this.srv().sendMsg("/node_free", ["i", this.id]);
    }

    /**
     * Pauses (`flag: false`) or resumes this node -- a synth or a whole group --
     * with `/node_run`. A paused node stays in the tree and keeps its state but
     * is skipped; this is what resumes a synth parked by `PAUSE_SELF`.
     */
    run(flag = true): void {
        this.srv().sendMsg("/node_run", ["i", this.id], ["i", flag ? 1 : 0]);
    }

    /** Pauses this node (`/node_run ... 0`). */
    pause(): void {
        this.run(false);
    }

    /** Resumes this node (`/node_run ... 1`). */
    resume(): void {
        this.run(true);
    }

    /**
     * Moves this node **immediately before** `target`, as its sibling
     * (`/node_before`). Answers this node.
     *
     * This is `AddAction.BEFORE` applied to a node that already exists: the
     * constructor places a node when it is made, and this is how one is moved
     * afterwards. Running earlier in the pass, it is now read by `target`
     * rather than reading it -- the same trade the placement always was.
     *
     * In an auto-sorted group (see {@link Group.autoOrder}) the buses order
     * the nodes, so a move that contradicts them replies `/fail`.
     */
    before(target: NodeLike): this {
        this.srv().sendMsg("/node_before", ["i", this.id], ["i", nodeId(target)]);
        return this;
    }

    /**
     * Moves this node **immediately after** `target`, as its sibling
     * (`/node_after`). Answers this node.
     *
     * `AddAction.AFTER` for a node that already exists, and the usual placement
     * for an effect: running later in the pass, it reads what `target` wrote
     * this block. Refused in an auto-sorted group ({@link Group.autoOrder})
     * where the buses say otherwise.
     */
    after(target: NodeLike): this {
        this.srv().sendMsg("/node_after", ["i", this.id], ["i", nodeId(target)]);
        return this;
    }

    /**
     * Moves several nodes to one place at once, **keeping the order they are
     * given in** (`/node_order`), with this node as the target. Answers this
     * node.
     *
     * The first node lands where `action` says relative to this one; each one
     * after it lands right behind the previous, so a chain arrives as a chain
     * rather than as a race between five commands:
     *
     * ```ts
     * voice.order([filter, reverb, limiter]);   // in that order, after `voice`
     * mixer.order([drums, bass], { action: AddAction.HEAD });
     * ```
     *
     * `action` takes the four placements a move admits -- `AddAction.HEAD` and
     * `AddAction.TAIL` put them inside this node, which must then be a group,
     * `AddAction.BEFORE` and `AddAction.AFTER` beside it. `AddAction.REPLACE`
     * is not one of them: it frees what it replaces, and this command moves.
     * In an auto-sorted group ({@link Group.autoOrder}) it is allowed beside
     * one of its nodes, where the buses leave the order open.
     *
     * @param nodes - the nodes to move, in the order they must end up in.
     * @param action - where they go relative to this node; the tail of the
     *   list, `AddAction.AFTER`, by default.
     */
    order(
        nodes: readonly NodeLike[],
        { action = AddAction.AFTER }: { action?: AddAction } = {},
    ): this {
        if (action === AddAction.REPLACE) {
            throw new RangeError(
                "order() moves nodes: REPLACE frees the target, so it is not "
                    + "one of the four placements",
            );
        }
        if (nodes.length > 0) {
            this.srv().sendMsg(
                "/node_order",
                ["i", action],
                ["i", this.id],
                ...nodes.map((node): MsgArg => ["i", nodeId(node)]),
            );
        }
        return this;
    }
}

/**
 * One running instance of a def -- a voice, sounding now.
 *
 * A def is a recipe and a synth is one performance of it: several synths of the
 * same def run at once, each with its own controls and its own envelope. **Both
 * def families instantiate the same way**, because the server names a def rather
 * than a kind -- a `SynthDef` (a UGen graph) and a `FaustDef` (JIT-compiled DSP)
 * are peers, and a synth of either is the same node in the same tree, driven by
 * the same `Node.set`. The def has to be installed first, so send it before
 * naming it here.
 *
 * A synth's controls are its surface. Set them by name with `Node.set`, or hand
 * one over to a `Bus` with `Node.map` so it follows whatever that bus carries --
 * that is how one modulator drives many voices with the client out of the loop.
 *
 * How it ends is usually not your call. A def with an envelope frees its own
 * synth when the envelope finishes (`DoneAction.FREE_SELF`), which is what makes
 * a note a note; `Node.free` is for the ones with no end of their own -- a drone,
 * a live effect, a take being cut short.
 *
 * A note that ends itself, and a drone that does not:
 *
 * ```ts
 * import { FaustDef, Server, Synth, SynthDef } from "clausters";
 * import { DoneAction, Env, boxes as box, control, envGen, out, sine } from "clausters/defs";
 *
 * const s = await new Server().boot();
 *
 * // a UGen graph
 * await new SynthDef("note",
 *     out(0, sine(control("freq", 440.0)).mul(0.2)
 *         .mul(envGen(Env.perc(), { doneAction: DoneAction.FREE_SELF })))).send(s);
 *
 * // the other family: Faust DSP the server JIT-compiles, here point-free
 * // over its standard library
 * const d = FaustDef.fromBox(
 *     "drone", box.faust("os.osc").call(box.hslider("freq", 60.0, 20.0, 2000.0, 0.01)).mul(0.1));
 * await d.send(s);
 *
 * new Synth("note", { freq: 660.0 }, { server: s });   // sounds, then frees itself
 * const n = new Synth("drone", {}, { server: s });     // same call, other family
 * n.set({ freq: 55.0 });                               // and the same control surface
 * n.free();
 * ```
 */
export class Synth extends Node {
    /** The name of the def this synth is running. */
    readonly defname: string;

    /**
     * Starts a synth from a def already loaded on the server, by name
     * (`/synth_new`). **Building one is starting it**: the id comes from the
     * server's `NodeIdAllocator` and the command goes out here, so the synth
     * is sounding by the time the constructor returns.
     *
     * ```ts
     * const g = new Group();
     * const n = new Synth("beep", { freq: 440 }, { target: g });
     * ```
     *
     * An unknown def name throws nothing here: the command is
     * fire-and-forget, the server answers `/fail` on its own channel, and the
     * handle carries an id no node was created for -- `info()` reports it as
     * not existing.
     *
     * @param defname a def already installed on the server, of either family.
     * @param controls the controls overriding the def's defaults, as an
     *   object or a list of `[name, value]` pairs.
     */
    constructor(defname: string, controls?: Controls, options: Placement = {}) {
        const server = resolveServer(options.server);
        super(options.adopt ?? createNode(server, "/synth_new", defname, controls, options),
            server);
        this.defname = defname;
    }

    /**
     * A handle on a synth that is **already** on the server, named by the id
     * something else reported (a responder, a tree query, the GUI). Sends
     * nothing.
     */
    static fromId(id: number, defname: string, server?: Server): Synth {
        return new Synth(defname, undefined, { adopt: id, server });
    }
}

/**
 * **N voices of one def, given to notes**: one node of the tree holding
 * `voices` instances of a SynthDef or a FaustDef, all built with it.
 *
 * A note reaching it -- from the event bus its `notes` control names (what
 * `Server.midiBind` routes a channel to, or what `Server.busEvent` writes), or
 * given to it directly with `Node.nodeEvent` -- takes a free voice, resets it
 * on its own memory and starts it with the note's frequency and amplitude;
 * the note's end closes its `gate`, or frees the voice when the def has none.
 * A voice whose def frees itself is free again, and with every voice busy a
 * note takes the oldest released one, else the oldest held. So a note never
 * makes a node: an `Event` whose `instrument` is this node plays one of its
 * voices.
 *
 * ```ts
 * const bus = server.eventBuses.alloc();
 * const keys = new Voices("default", 8, { notes: bus }, { server }); // reads the bus
 * server.midiBind(0, bus);                                          // MIDI channel 0 writes it
 * ```
 *
 * It is a `Node`: `set` reaches every voice (and the voices to come), `free`
 * frees them all.
 */
export class Voices extends Node {
    /** The def its voices are instances of. */
    readonly defname: string;
    /** How many voices it holds. */
    readonly voices: number;

    /**
     * Makes the node (`/voices_new`) with `voices` (1-256) instances of the
     * def named `defname`, already loaded on the server. `controls` are the
     * def's, set on every voice, and `notes`, the event bus it reads.
     * `target` and `action` place it as `Synth` does. A plugin def (which
     * plays its own voices), a GraphDef and a def holding a `diskIn` or
     * `diskOut` are refused by the server with `/fail`.
     */
    constructor(defname: string, voices = 16, controls?: Controls, options: Placement = {}) {
        const server = resolveServer(options.server);
        const { target = ROOT_NODE_ID, action = AddAction.TAIL } = options;
        const id = options.adopt ?? server.nodes.alloc();
        if (options.adopt === undefined) {
            server.sendMsg(
                "/voices_new",
                String(defname),
                ["i", id],
                ["i", action],
                ["i", nodeId(target)],
                ["i", Math.trunc(voices)],
                ...flattenControls(controls),
            );
        }
        super(id, server);
        this.defname = defname;
        this.voices = Math.trunc(voices);
    }

    /**
     * What a note sets on its voice (`/voices_map`): `selector` is `"note"`
     * (the frequency, `freq` by default), `"vel"` (the amplitude, `amp`),
     * `"gate"`, `"bend"`, `"pressure"`, `"poly"` (a note's own pressure),
     * `"timbre"`, `"lift"` (release velocity) or `"ccN"`; `control` is one of
     * the def's, empty to clear the entry.
     */
    voiceMap(selector: string, control = ""): this {
        this.srv().sendMsg("/voices_map", ["i", this.id], String(selector), String(control));
        return this;
    }
}

/**
 * Allocates an id, sends the creation command and returns the id -- the one
 * shape `/synth_new` and `/graph_new` share.
 */
function createNode(
    server: Server,
    addr: string,
    defname: string,
    controls: Controls | undefined,
    { target = ROOT_NODE_ID, action = AddAction.TAIL }: Placement,
): number {
    const id = server.nodes.alloc();
    server.sendMsg(
        addr,
        defname,
        ["i", id],
        ["i", action],
        ["i", nodeId(target)],
        ...flattenControls(controls),
    );
    return id;
}

/**
 * A node that holds other nodes: an order, a handle and a boundary.
 *
 * A group makes no sound of its own. What it gives you is the three things a
 * script needs once it has more than one voice:
 *
 * - **A handle for many.** A group *is* a `Node`, so every command on `Node`
 *   applies to everything inside it at once -- `Node.set` reaches all the members
 *   that have that control, `Node.run` pauses them together, and `Node.free`
 *   frees the group and its contents in one command. That is one message instead
 *   of one per voice.
 * - **A place in the order.** The server processes the tree front to back, so a
 *   group is where you say *when* a stage runs: sources in one group, the effect
 *   that reads them in another after it. Aim a node at a group with `target`, and
 *   place it inside with an `AddAction`.
 * - **A lifetime.** Freeing the group ends everything it holds, which is how a
 *   section, a take or a voice with several nodes is cut as a unit.
 *
 * The root group (id `0`, `ROOT_NODE_ID`) is always there and is what a node with
 * no `target` is added to. Two constructors build a group that is *not* empty:
 * `graph` instantiates a GraphDef -- a named configuration of several defs
 * already wired to each other -- and `voice` spawns one more voice inside a
 * running instance of one.
 *
 * Sources and an effect, ordered by their groups rather than by luck:
 *
 * ```ts
 * import { AddAction, Bus, Group, Server, Synth, SynthDef } from "clausters";
 * import { control, in_, out, sine } from "clausters/defs";
 *
 * const s = await new Server().boot();
 * await new SynthDef("voice",
 *     out(control("bus", 0.0), sine(control("freq", 440.0)).mul(0.2))).send(s);
 * await new SynthDef("wash",
 *     out(0, in_(control("bus", 0.0)).mul(control("amp", 0.5)))).send(s);
 *
 * const bus = Bus.audio(1, { server: s });                                  // where they meet
 * const src = new Group({ server: s });                                     // runs first
 * const fx = new Group({ target: src, action: AddAction.AFTER, server: s }); // reads what it wrote
 *
 * for (const freq of [220.0, 277.0, 330.0]) {
 *     new Synth("voice", { freq, bus: bus.index }, { target: src, server: s });
 * }
 * new Synth("wash", { bus: bus.index }, { target: fx, server: s });
 *
 * src.set({ freq: 110.0 });   // every voice at once; the wash has no freq
 * src.free();                 // the three voices, one command
 * fx.free();
 * ```
 */
export class Group extends Node {
    /**
     * An empty group in the node tree (`/group_new`), optionally labelled --
     * see {@link Group.rename} for what a name is. Building one creates it,
     * as with `Synth`.
     *
     * The label travels with the creation, in one message: a group is born
     * knowing what it is. `rename` is for changing it afterwards. A name the
     * server refuses (see {@link Group.rename} for the rules) refuses the
     * **creation**: no group appears, rather than an anonymous one you did not
     * ask for.
     */
    constructor(options: GroupOptions = {}) {
        const server = resolveServer(options.server);
        super(options.adopt ?? createGroup(server, options), server);
    }

    /**
     * Orders this group's children by **what they read and write**
     * (`/group_sortMode`) instead of by the order they were added in, now and
     * on every later change. Answers this group.
     *
     * The server infers the dependency from the buses each def touches: a node
     * that reads a bus runs after the node that writes it. That is the
     * bookkeeping `AddAction.BEFORE`/`AddAction.AFTER` are for, done by the
     * side that already knows the graph -- add the members in any order and the
     * chain comes out right, including after one is freed or retargeted
     * ({@link Node.map}).
     *
     * What is left to say by hand there is what the buses leave open:
     * {@link Node.before}, {@link Node.after} and {@link Node.order} beside a
     * node of the same group place two that nothing connects, or the inserts
     * of a chain, which all replace one bus. A move the buses contradict, and
     * any other into the group ({@link Group.head}, {@link Group.tail}),
     * replies `/fail`. Pass `false` to hand the order back.
     *
     * What the server inferred is readable, which is the point of a rule
     * nobody typed: {@link Server.queryTree} reports the order it chose and
     * {@link Server.dumpGraph} the connections it read.
     *
     * @param mode - `true` to sort by the buses, `false` for manual order.
     */
    autoOrder(mode = true): this {
        this.srv().sendMsg("/group_sortMode", ["i", this.id], ["i", mode ? 1 : 0]);
        return this;
    }

    /**
     * Says that the order of this group's children, and of everything under
     * them, **is the order the signal runs in**, so the server aligns its
     * paths (`/group_sortMode` with mode 2). Answers this group.
     *
     * A convolution, a spectral chain or a plugin gives what it is given some
     * samples later, and says how many. Where its path meets one without it
     * the server delays the other, so the two add up in time. It does so where
     * it knows the order to be right: in a group that {@link Group.autoOrder}
     * sorts, and in one that says so with this verb, which sorts nothing and
     * refuses no manual move. The two are modes of one setting, so each takes
     * the place of the other; pass `false` to say neither.
     *
     * {@link Server.dumpGraph} reports the delays the server planned, and what
     * it left out and why.
     *
     * @param mode - `true` to say it, `false` to take it back.
     */
    compensate(mode = true): this {
        this.srv().sendMsg("/group_sortMode", ["i", this.id], ["i", mode ? 2 : 0]);
        return this;
    }

    /**
     * Runs this group's independent children **at the same time**
     * (`/group_parallel`), on the server's DSP worker threads. Answers this
     * group.
     *
     * It is the same dependency analysis {@link Group.autoOrder} uses, read for
     * a different purpose: members that touch no bus in common cannot affect
     * each other, so they are grouped into stages and a stage's members run on
     * whatever workers are free. The result is **bit-identical** to running
     * them one after another -- this asks for the same samples sooner, never for
     * different ones -- and an offline render takes it too.
     *
     * Two things decide whether it does anything. The server needs worker
     * threads, which the engine in a page has none of -- it is one thread, so
     * the flag is remembered there and everything stays sequential, exactly as
     * on a native server started without `--workers`. And the graph needs the
     * width: a stage with fewer members than workers caps the gain at the
     * member count, and a graph that already fits in one core gains nothing.
     * Measure rather than assume.
     *
     * @param mode - `true` to run the stages in parallel, `false` for strict
     *   order.
     */
    parallel(mode = true): this {
        this.srv().sendMsg("/group_parallel", ["i", this.id], ["i", mode ? 1 : 0]);
        return this;
    }

    /**
     * Moves each node to the **head** of this group (`/group_head`) -- first in
     * the order, before everything already there. Answers this group.
     *
     * `AddAction.HEAD` for nodes that already exist, and the way a node is
     * moved *into* a group rather than beside one. Each node is placed at the
     * head in turn, so `g.head(a, b)` leaves `b` first; {@link Node.order} is
     * the verb that keeps a list's order instead. Refused when this group is
     * auto-sorted ({@link Group.autoOrder}).
     */
    head(...nodes: NodeLike[]): this {
        return this.moveInto("/group_head", nodes);
    }

    /**
     * Moves each node to the **tail** of this group (`/group_tail`) -- last in
     * the order, after everything already there. Answers this group.
     *
     * `AddAction.TAIL` for nodes that already exist. Refused when this group is
     * auto-sorted ({@link Group.autoOrder}).
     */
    tail(...nodes: NodeLike[]): this {
        return this.moveInto("/group_tail", nodes);
    }

    /**
     * The shared body of {@link Group.head} and {@link Group.tail}: both send
     * (groupID, nodeID) pairs, so one node or twenty is one message.
     */
    private moveInto(addr: string, nodes: readonly NodeLike[]): this {
        if (nodes.length > 0) {
            const args: MsgArg[] = [];
            for (const node of nodes) {
                args.push(["i", this.id], ["i", nodeId(node)]);
            }
            this.srv().sendMsg(addr, ...args);
        }
        return this;
    }

    /**
     * A handle on a group that is **already** on the server, named by the id
     * something else reported. Sends nothing.
     */
    static fromId(id: number, server?: Server): Group {
        return new Group({ adopt: id, server });
    }

    /**
     * Relabels this group (`/group_name`), or clears the label with `""`.
     *
     * A name does not replace the id: every command still addresses the group
     * by id, and this one is no exception. What it adds is a way to *say* which
     * group you mean -- the label comes back in every node report
     * ({@link Node.info}, `Server.queryTree`) and names one segment of the group's
     * path, which `Server.groupAt` resolves. That is what makes a mixer's
     * channels, its busses and its master addressable by what they are instead
     * of by the ids they happened to get.
     *
     * The server rejects a name already taken by a sibling, one that is all
     * digits (an unnamed group answers to its id in a path, so a numeric name
     * would be ambiguous) and one containing `/` (the server composes the path,
     * the client does not).
     */
    rename(name: string): void {
        this.srv().sendMsg("/group_name", ["i", this.id], name);
    }

    /**
     * Instantiates a GraphDef already loaded on the server, by name
     * (`/graph_new`), as a wired group, with `ports` overriding the def
     * defaults. Drive the returned group through the surface with `set`
     * (`/node_set` resolves names against the surface, not the private members)
     * and tear it down with `free` (which also reclaims its private buses).
     */
    static graph(defname: string, ports?: Controls, options: Placement = {}): Group {
        const server = resolveServer(options.server);
        return Group.fromId(
            createNode(server, "/graph_new", defname, ports, options),
            server,
        );
    }

    /**
     * Builds one more of a named **slot** (`/graph_addSlot`) inside this running
     * GraphDef instance, wired to its shared private buses.
     *
     * A slot is a member there is a changing number of -- a clip on a track, an
     * effect in a chain, a voice of an instrument -- so this is how many of them
     * there are right now. `ports` overrides that slot's port defaults. An
     * **open** slot (one whose member is `"open": true`) holds the def
     * `defName` names, and answers that def's controls as its ports. What it
     * returns is what was built, a group of the slot's members or the one
     * member it has: drive it through its surface with `set` and free it with
     * `free`.
     */
    addSlot(slot: string, ports?: Controls, defName?: string): Group {
        const server = this.srv();
        const id = server.nodes.alloc();
        const held: ["s", string][] = defName === undefined ? [] : [["s", String(defName)]];
        server.sendMsg(
            "/graph_addSlot",
            ["i", this.id],
            ["s", String(slot)],
            ["i", id],
            ...held,
            ...flattenControls(ports),
        );
        return Group.fromId(id, server);
    }

    /**
     * Moves this slot (a group from `addSlot`) into another running instance
     * (`/graph_moveSlot`) -- a clip dragged to another track.
     *
     * The slot is not built again: the server re-wires it to the new
     * instance's private buses, so its ports, whatever is mapped onto them and
     * the slots nested inside it all stay. The new instance must declare the
     * same slot with the same members, which two instances of one GraphDef
     * always do. Answers this group.
     */
    moveSlot(instance: NodeLike): this {
        this.srv().sendMsg("/graph_moveSlot", ["i", this.id], ["i", nodeId(instance)]);
        return this;
    }

    /**
     * Spawns a per-voice sub-graph (`/graph_newVoice`) inside this running
     * GraphDef instance, wired to its shared private buses -- the slot named
     * `"voice"`, spelled the way it was before slots had names, and what a MIDI
     * note spawns.
     */
    voice(ports?: Controls): Group {
        const server = this.srv();
        const id = server.nodes.alloc();
        server.sendMsg(
            "/graph_newVoice",
            ["i", this.id],
            ["i", id],
            ...flattenControls(ports),
        );
        return Group.fromId(id, server);
    }
}

/** Allocates an id and sends the `/group_new` that creates the group. */
function createGroup(
    server: Server,
    { name, target = ROOT_NODE_ID, action = AddAction.TAIL }: GroupOptions,
): number {
    const id = server.nodes.alloc();
    const args: MsgArg[] = [["i", id], ["i", action], ["i", nodeId(target)]];
    if (name) args.push(name);
    server.sendMsg("/group_new", ...args);
    return id;
}

/**
 * The registry of the client's node-id range.
 *
 * Node ids name slots of a finite boot-time resource (the server's node
 * table), so the allocator is an occupancy map, not a counter: every id
 * handed out stays tracked until the server reports the node's death
 * (`/node_end`, fed in through `free`), which makes it allocatable again -- the
 * space never exhausts while nodes keep dying.
 *
 * It carries no range of its own: the client range is a property of the
 * server (the partition scales from `--max-nodes`), so the `Server` sizes it
 * through the core's id spaces, the same partition the server applies.
 */
export class NodeIdAllocator {
    private readonly spaces: IdSpaces;

    /**
     * The node-id space of a client's {@link IdSpaces}: the partition's client
     * range sliced by the share, unbounded for a score. The range and the
     * slicing are the core's (`clausters_core::wire::ids`), so every endpoint hands
     * out node ids by one rule.
     */
    constructor(spaces: IdSpaces) {
        requireCore("a node id allocator");
        this.spaces = spaces;
    }

    /**
     * A free node id. Throws when the whole range is in flight -- allocation
     * never wraps into ids that may still be alive.
     */
    alloc(): number {
        try {
            return this.spaces.alloc("nodes", 1);
        } catch {
            throw new AllocationError(
                "out of node ids: the client range is fully in flight " +
                    "(nodes are recycled when their /node_end arrives)",
            );
        }
    }

    /**
     * Returns `id` to the pool -- called when its `/node_end` arrives. Ids
     * outside the client range (another owner's) and ids not currently
     * allocated are ignored: every node death on the server is reported, not
     * only those of nodes this client created.
     */
    free(id: number): void {
        this.spaces.nodeEnded(id);
    }

    /** How many ids are allocated (alive or in flight) right now. */
    get inUse(): number {
        return this.spaces.inUse("nodes");
    }
}
