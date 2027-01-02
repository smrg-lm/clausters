// The audio server, driven over the carrier seam (mirrors
// `clausters/defs/server/`).
//
// A `Server` is the only object that knows a connection: defs, nodes, buses
// and buffers are built transport-agnostically and reach the server through
// here. Which carrier is underneath -- the in-page engine or a `--ws` native
// server -- is `Connection`'s business and never named above it.
//
// **Everything that waits is a promise.** Where the Python client blocks a
// thread on a reply (`sync`, `add_synthdef(wait=True)`), this one returns a
// promise: the browser has one thread and the page must keep running. So the
// discipline the Python client states as "never block in a routine" is here
// simply `await`.
//
// **Argument typing.** A JS number is a double, with no int/float
// distinction, so this module tags by **position**, not by value: node ids,
// bus indices, buffer numbers and add actions go out as int32, control values
// as float32 -- which is what each of them is. The free-form `sendMsg` infers
// (an integral number is an int32) and takes an explicit `[tag, value]` pair
// wherever that guess is wrong.
//
// **Where things live.** This module holds the `Server` itself -- the
// connection, the allocators, the raw OSC paths, the request machinery and the
// server's own lifecycle. Beside it, `options` (the configuration it is sized
// from and the configuration it reports), `queries` (what a running server
// holds), `streams` (the subscriptions the server pushes), `transport` (the
// shared beat grid, and the group it governs) and `midi` (what the server's
// MIDI plays) -- the same split the Python
// package makes, as mixins rather than collaborators precisely so no attribute
// path moves.
//
// The sample-clock tracking a `sampleTimebase()` sets up is not here either:
// it is `defs/clocksync.ts`, one class per carrier, as in the Python client.
// This handle only resolves which one and keeps it.

import {
    encodeBundle,
    encodeImmediateBundle,
    encodeMessage,
    oscArg,
    toBundle,
} from "../../base/osc.ts";
import type { MsgArg, OscMessage, TimedMessage } from "../../base/osc.ts";
import { ROOT_NODE_ID } from "../node.ts";
/**
 * This area's logger -- every message and bundle sent to the audio server, and
 * every reply. Silent unless `CLAUSTERS_LOG=server` (or `watch("server")`).
 */
const log = area("server");

export type { TimedMessage } from "../../base/osc.ts";
import type { Connection, PageConnection } from "../../base/connection.ts";
import { pageConnection, portConnection, OscNrtInterface, OscWsInterface } from "../../base/connection.ts";
import { defaultLinks } from "../../base/links.ts";

/**
 * The link to its page's engine a worker's starter left it, when this realm
 * is a worker of that kind: what the default transport reaches there, since a
 * worker has no engine of its own to bring up or attach to.
 */
function workerEngineLink(): MessagePort | null {
    if (typeof AudioContext !== "undefined") return null;
    return defaultLinks()?.engine ?? null;
}
import { engine as ownEngine, pageEngineIfUp } from "../../engine/server.ts";
import type { ClaustersServer } from "../../engine/server.ts";
import { loadCore } from "../../base/core.ts";
import { OscReceiver } from "../../base/receiver.ts";
import type { OscHandler } from "../../base/receiver.ts";
import { OscFunc } from "../../responders.ts";
import { _dataFolders } from "../../project.ts";
import type { Project } from "../../project.ts";
import type { RenderOptions, RenderStats } from "../../render.ts";
import { main } from "../../base/main.ts";
import { Moment } from "../../base/moment.ts";
import { LogicalTimebase, SampleClockTimebase } from "../../base/timebase.ts";
import type { Timebase } from "../../base/timebase.ts";
import { sampleClockOf } from "../clocksync.ts";
import type { ServerSampleClock } from "../clocksync.ts";
import type { TempoClock } from "../../base/clock.ts";
import { CurveEmitter } from "../../seq/curves.ts";
import { nodeNoteRender, synthRender, taggedMessage } from "../../seq/event.ts";
import type { Event } from "../../seq/event.ts";
import { CommandError, ReplyTimeout, ServerError } from "../../errors.ts";
import { IdSpaces, requireCore } from "../../base/core.ts";
import { NodeIdAllocator } from "../node.ts";
import { WHOLE_SHARE } from "../../base/ids.ts";
import { pageIds } from "../../base/pool.ts";
import type { IdShare } from "../../base/ids.ts";
import { AudioBusAllocator, ControlBusAllocator, EventBusAllocator } from "../bus.ts";
import { BufferAllocator } from "../buffer.ts";
import {
    DEFAULT_AUDIO_BUSES,
    DEFAULT_CONTROL_BUSES,
    DEFAULT_EVENT_BUSES,
    DEFAULT_MAX_BUFFERS,
    DEFAULT_MAX_NODES,
    DEFAULT_TAPS,
    DEFAULT_TRANSPORTS,
} from "./options.ts";
import type { ServerInfo, ServerSizing } from "./options.ts";
import { ServerMidi } from "./midi.ts";
import { ServerRecording } from "./recording.ts";
import { ServerQueries, serverInfoOf } from "./queries.ts";
import { ServerStreams } from "./streams.ts";
import { ServerTransport } from "./transport.ts";
import { area } from "../../base/log.ts";
import { NotesPlayback } from "../../seq/playback.ts";

// The package's public surface: `Server` plus what its configuration is made
// of. The names re-exported here are the ones the module answered to before it
// became a package, so importing from `defs/server` is unchanged.
export {
    DEFAULT_AUDIO_BUSES,
    DEFAULT_CONTROL_BUSES,
    DEFAULT_MAX_BUFFERS,
    DEFAULT_MAX_GRAPH_CHILDREN,
    DEFAULT_MAX_NODES,
    DEFAULT_MAX_UGEN_INPUTS,
    DEFAULT_SAMPLE_RATE,
    DEFAULT_TAP_FRAMES,
    DEFAULT_TAPS,
    DEFAULT_TRANSPORTS,
    formatLoad,
    formatProfile,
    formatServerInfo,
    formatServerStatus,
    loadName,
} from "./options.ts";
export type { Load, Profile, ProfileRow, ServerInfo, ServerSizing, ServerStatus } from "./options.ts";
import type { Load, Profile, ServerStatus } from "./options.ts";
import { profileDifference } from "./options.ts";
export { ServerMidi, formatMidiBinding } from "./midi.ts";
export { ServerRecording } from "./recording.ts";
export type { RecordOptions } from "./recording.ts";
export type { MidiBinding, MidiBindOptions } from "./midi.ts";
export { ServerQueries } from "./queries.ts";
export { ServerStreams } from "./streams.ts";
export { ServerTransport, Transport } from "./transport.ts";
export type { TransportGrid, TransportState } from "./transport.ts";

/**
 * A plain value a message argument may take, or an explicit `[tag, value]`
 * pair when the inferred type is wrong (the codec's own type -- re-exported
 * here, where the commands take it).
 */
export type { MsgArg };

/** The handle's default reply timeout, in seconds. */
const DEFAULT_TIMEOUT = 5.0;

/** Where `clausters --ws` listens, when a handle names no address. */
const DEFAULT_WS_URL = "ws://127.0.0.1:57120";

/**
 * Where a handle's server is. The reference client's `transport`, with the
 * values a browser actually has: it can run the server in this tab, and it can
 * reach one over a WebSocket. It has no TCP and no UDP, which is why those two
 * names are absent rather than renamed.
 */
export type ServerTransportName = "page" | "ws";

/**
 * What {@link Server} is built with -- the reference client's constructor, in
 * the shape a page takes it.
 */
export interface ServerOptions {
    /** Where the server is; `"page"` (the default) or `"ws"`. */
    transport?: ServerTransportName;
    /** The `clausters --ws` address, when `transport` is `"ws"`. */
    url?: string;
    /**
     * *Which* in-page engine, when it is not this page's own -- the address of
     * a server in a tab, where the reference client uses a port. Read it off a
     * handle that booted one ({@link Server.engine}) to point a second handle
     * at the same server, which is what `attach` is for.
     */
    engine?: ClaustersServer | null;
    /**
     * A carrier built by hand, which wins over `transport` -- the reference
     * client's `interface=`. This is how an offline handle is made
     * (`new Server({ connection: new OscNrtInterface() })`, the page's
     * `Server(interface=OscNrtInterface())`) and how a handle is pointed at one
     * particular engine among several.
     */
    connection?: Connection;
    /** Seconds of scheduling headroom added to every timed send. */
    latency?: number;
    /**
     * The server's capacities, when they are known without asking.
     *
     * No counterpart in the reference client, and it needs none: there a
     * `Server` handle is built against a process whose options the same script
     * chose, so the numbers are already known. A page's engine is compiled with
     * its defaults and a handle that never boots or attaches has nothing to ask,
     * which is the case this exists for -- an offline score, or a handle sized by
     * whoever knows.
     */
    sizing?: Partial<ServerSizing>;
    /** The handle's own default reply wait, in seconds. */
    timeout?: number;
    /** This handle's slice of the id space, for a shared server. */
    share?: IdShare;
}

interface Pending {
    match: (msg: OscMessage) => boolean;
    resolve: (msg: OscMessage) => void;
    reject: (error: Error) => void;
    timer: ReturnType<typeof setTimeout>;
}

// The mixin surface, merged so `server.queryTree(...)` types as its own. A
// line comment, not a doc comment: a doc comment here would be shown as the
// class's, in place of the one on `class Server`.
export interface Server
    extends ServerQueries, ServerStreams, ServerTransport, ServerMidi, ServerRecording {}

/**
 * What {@link Server.boot} and {@link Server.attach} take: the same three
 * questions either way, since what differs between them is where the server
 * comes from and not what the handle does about it.
 */
export interface ServerBootOptions {
    /**
     * Resize this handle's allocators from the server's own capacities
     * ({@link Server.reconcile}). Worth leaving on: a server this page did not
     * bring up may have been started with other flags, and allocators sized
     * from the wrong numbers hand out node ids and buses it does not have.
     */
    reconcile?: boolean;
    /** Register for the server's pushes, which is what recycles node ids. */
    notify?: boolean;
    /** The wait for the opening round trips; the handle's own by default. */
    timeout?: number;
    /**
     * Make this the **default session's** server when there is none, so the
     * free-standing verbs (`play`, `render`, a bare `new Synth`) resolve it
     * with nothing else wired. First-wins: a server already adopted is not
     * displaced. The reference client's `adopt_default`.
     */
    adoptDefault?: boolean;
}

/**
 * The second of a score a moment falls on.
 *
 * A clock's moment is its beat through the map, from the clock's origin on the
 * run's `LogicalTimebase`. A clockless one (`sendBundleAfter`) is a delay from
 * the run's current second: the second the routine sending it was woken on, or
 * 0 outside any routine.
 *
 * Never before the run's current second: a beat a `TempoClock.locate` has left
 * behind wakes late, and a live server plays a past timetag now, so a score
 * places it now too.
 */
function scoreSecs(when: Moment): number {
    const clock = when.clock;
    if (clock === null) {
        const timebase = main.currentRoutine?.clock?.timebase;
        return (timebase instanceof LogicalTimebase ? timebase.now() : 0) + when.beat;
    }
    const timebase = clock.timebase;
    if (!(timebase instanceof LogicalTimebase)) return when.secs();
    return Math.max((clock.pacingOrigin ?? 0) + when.secs(), timebase.now());
}

/**
 * A handle on a Clausters server: what the client sends through.
 *
 * It owns the carrier and the allocators of the server's nodes, buses and
 * buffers, and every command, query and def send goes through it. Building one
 * starts nothing: `boot` starts a server and attaches to it, `attach` takes a
 * server that is already running, and `quit` stops it. What it is built with is
 * {@link ServerOptions}: where the server is (this page's engine or one over a
 * WebSocket), a carrier built by hand (an offline score's, for instance), the
 * latency, the timeout and the slice of the id spaces a shared server gives this
 * handle.
 */
export class Server {
    // Where this handle's server is, and its address -- the constructor's
    // `transport`/`url`. Private, and named apart from the option, because
    // `Server.transport()` is already the transport grid's query; the reference
    // client keeps its own `transport=` out of the instance for the same
    // reason, the argument choosing a carrier rather than naming a field.
    private readonly carrierKind: ServerTransportName;
    private readonly carrierUrl: string;
    private conn: Connection | null;
    private audio: ClaustersServer | null;

    /**
     * The in-page engine this handle talks to, once it has one -- `null` over a
     * socket or a score, where there is no engine in this tab to name.
     *
     * This is a server's *address* in a page: hand it to a second handle
     * (`new Server({ engine: first.engine }).attach()`) to reach the same
     * server, the way the reference client hands a second handle the port.
     */
    get engine(): ClaustersServer | null {
        // A handle built over a page connection never opened an engine itself,
        // and the connection names the one it is a client of.
        return this.audio ?? (this.conn as Partial<PageConnection> | null)?.engine ?? null;
    }
    private recv: OscReceiver | null = null;
    /**
     * Whether the carrier this handle holds is one **it opened** (in `boot` or
     * `attach`) rather than one handed to the constructor.
     *
     * It is the ownership rule the class already runs on, applied to the
     * carrier: a handle replaces what it opened and never closes what it was
     * lent. Only the first kind can be reopened at all -- a connection built
     * elsewhere came with no recipe for making another.
     */
    private openedCarrier = false;
    /**
     * Whether this handle reached the page's own engine by attaching, which
     * makes it one of the page's allocators rather than a client of its own.
     */
    private onPageEngine = false;

    /**
     * The carrier this handle talks over.
     *
     * A handle opens it in `boot`/`attach` (or is handed one), so asking before
     * either says which of the two is missing rather than returning something
     * that reaches nothing.
     */
    get connection(): Connection {
        if (!this.conn) {
            throw new ServerError(
                "this handle has no carrier yet -- boot() one, attach() to a " +
                    "server already running, or build it with an explicit " +
                    "`connection`.",
            );
        }
        return this.conn;
    }
    /**
     * The slice of the server's client id space this handle allocates from --
     * the whole of it unless a second client shares the server (`IdShare`).
     * Halved by {@link Server.splitShare}.
     */
    share: IdShare;
    /**
     * The sizes this client's allocators were built against -- the constructor's
     * guess until {@link Server.reconcile} replaces it with the server's own
     * answer, which is why neither this nor the allocators under it is `readonly`.
     */
    sizing: ServerSizing;
    /**
     * The sample rate the server runs at, as `/server_query` answered it to
     * {@link Server.reconcile}; `null` on a handle that never asked. What
     * steps a value once a block reads it here, since it cannot await a query.
     *
     * @internal
     */
    sampleRate: number | null = null;
    /**
     * The four allocators, built on first use rather than in the constructor.
     *
     * Every one of them is a core registry, and the core is wasm a page loads:
     * `boot`/`attach` await that load themselves, so a handle built before it
     * would otherwise die inside the constructor on a module nobody had loaded
     * yet. Nothing reads an allocator before a verb has run, and
     * {@link Server.reconcile} replaces them with the running server's own
     * sizes, so building them late costs nothing and removes the one thing the
     * constructor did that could fail.
     */
    private built: {
        ids?: IdSpaces;
        nodes?: NodeIdAllocator;
        audioBuses?: AudioBusAllocator;
        controlBuses?: ControlBusAllocator;
        buffers?: BufferAllocator;
        eventBuses?: EventBusAllocator;
    } = {};

    /**
     * **This client's id spaces** on this server: one `IdSpaces` the four
     * allocators are views of, shaped by `sizing` and sliced by `share` -- the
     * core's policy (`clausters_core::wire::ids`), so the outputs and inputs at the bottom of
     * the audio space are the server's own count and the GraphDef windows stay
     * clear. The transports a sequence played on its own takes one of are a
     * space of it too. A score's node space is unbounded: an offline score has no
     * `/node_end` stream to recycle from.
     */
    get ids(): IdSpaces {
        // **On the page's engine the page is one client**: a handle attached
        // to it with no share of its own allocates from the page's one space,
        // which the page splits with its GUI host.
        if (this.onPageEngine && this.share.of === 1 && !this.scoring) return pageIds();
        if (this.built.ids === undefined) {
            requireCore("the id spaces");
            const s = this.sizing;
            this.built.ids = this.scoring
                ? IdSpaces.score(
                      s.maxNodes,
                      s.audioBuses,
                      s.channels,
                      s.inputChannels,
                      s.controlBuses,
                      s.maxBuffers,
                      s.transports,
                      s.eventBuses,
                  )
                : new IdSpaces(
                      s.maxNodes,
                      s.audioBuses,
                      s.channels,
                      s.inputChannels,
                      s.controlBuses,
                      s.maxBuffers,
                      s.transports,
                      s.eventBuses,
                      this.share.index,
                      this.share.of,
                  );
        }
        return this.built.ids;
    }

    /**
     * **Splits this handle's id share with a second client** and returns the
     * half the other client takes.
     *
     * What a launcher does when it starts a client that allocates on this
     * server too -- `Session.gui` gives the GUI host its half. This handle
     * keeps the first half of its share of every space (node ids, buses,
     * buffers) and every id it already holds keeps its number; the other
     * client takes the second half.
     *
     * @throws Error when something this handle holds lies in the half it gives
     *   away, which would be a collision; nothing changes then.
     */
    splitShare(): IdShare {
        const index = 2 * this.share.index;
        const of = 2 * this.share.of;
        this.ids.narrow(index, of);
        this.share = { index, of };
        return { index: index + 1, of };
    }

    get nodes(): NodeIdAllocator {
        return (this.built.nodes ??= new NodeIdAllocator(this.ids));
    }

    set nodes(value: NodeIdAllocator) {
        this.built.nodes = value;
    }

    get audioBuses(): AudioBusAllocator {
        return (this.built.audioBuses ??= new AudioBusAllocator(this.ids));
    }

    set audioBuses(value: AudioBusAllocator) {
        this.built.audioBuses = value;
    }

    get controlBuses(): ControlBusAllocator {
        return (this.built.controlBuses ??= new ControlBusAllocator(this.ids));
    }

    set controlBuses(value: ControlBusAllocator) {
        this.built.controlBuses = value;
    }

    get buffers(): BufferAllocator {
        return (this.built.buffers ??= new BufferAllocator(this.ids));
    }

    set buffers(value: BufferAllocator) {
        this.built.buffers = value;
    }

    /** The event buses this handle allocates (`EventBusAllocator`). */
    get eventBuses(): EventBusAllocator {
        return (this.built.eventBuses ??= new EventBusAllocator(this.ids));
    }
    /**
     * Seconds added to every timed send -- the scheduling headroom. Kept here
     * so the sequencing layer (a later milestone) has one place to read it.
     *
     * A **score** carrier sets it to 0 in the constructor: latency is lead
     * time against a real deadline, and an offline render has none.
     */
    latency = 0.05;

    /**
     * Whether this handle writes a score instead of sending to a server --
     * the carrier's `timeMode`, read where the difference shows: how a bundle
     * is stamped, whether a confirmation can ever arrive, and whether node
     * ids have to be recycled.
     */
    get scoring(): boolean {
        return this.conn?.timeMode === "score";
    }
    /**
     * How long a reply is waited for, in seconds, when a call does not say.
     * The handle's, not a literal repeated at each call site: every method
     * taking a `timeout` leaves it optional and an absent one resolves here,
     * so `server.timeout = 30` moves them all at once.
     */
    timeout = DEFAULT_TIMEOUT;

    /**
     * Whether {@link Server.boot} brought this server up -- ownership, the way
     * the reference client remembers the process it started. It is what makes
     * {@link Server.close} stop the engine rather than only let go of it, and
     * what anything asking whether this page owns what it is talking to reads.
     */
    booted = false;

    private pending = new Set<Pending>();
    private handlers = new Set<(msg: OscMessage) => void>();
    private syncCounter = 0;
    /** The transport's frame ceiling, read once and cached (`bulkChunk`). */
    private maxFrame: number | null = null;
    /**
     * The previous {@link Server.load} reading, so each client differences its
     * own interval out of the server's cumulative counters instead of
     * resetting a window other clients share.
     */
    private lastLoad: { uptime: number; busy: Map<string, number> } | null = null;
    /**
     * The receiving door this server's connection is read through -- the one
     * place a packet is decoded, and the receiver a responder registers with
     * (`new OscFunc(fn, "/node_start", { recv: server.receiver })`, which is
     * also what the ambient default resolves to).
     *
     * The server's own reply handling is one handler on it, so what this
     * handle waits for and what a page's responders match arrive the same way
     * and in the same order.
     */
    get receiver(): OscReceiver {
        if (!this.recv) {
            throw new ServerError(
                "this handle has no receiving door yet -- it opens with the " +
                    "carrier, in boot() or attach().",
            );
        }
        return this.recv;
    }
    private readonly listener: OscHandler;

    /**
     * A handle on a server. **Reaches nothing**: it builds the allocators and
     * sends no packet, exactly as the reference client's `Server(...)` does,
     * which is what makes it cheap to name a server before there is one to
     * talk to.
     *
     * `transport` names where that server is, the way the reference names it
     * with a transport and an address, and the handle opens the carrier itself
     * when a verb needs it -- asynchronously, which a constructor cannot be but
     * {@link Server.boot} and {@link Server.attach} already are:
     *
     * - `"page"` (the default) -- the audio server compiled to wasm in this tab.
     * - `"ws"` -- a `clausters --ws` server at `url`.
     *
     * Then one of the two verbs, and **they are what say who owns what**, as in
     * the reference: {@link Server.boot} brings up a server this handle owns --
     * so two booted handles are two servers, not two views of one -- and
     * {@link Server.attach} connects to one already running and owns nothing.
     * With neither, the allocators keep `sizing` (the compiled defaults when it
     * is absent), which is right only for a server whose configuration you
     * already know -- an offline score, or one you sized yourself.
     */
    constructor(
        {
            transport = "page",
            url = DEFAULT_WS_URL,
            engine,
            connection,
            latency,
            sizing,
            timeout = DEFAULT_TIMEOUT,
            share = WHOLE_SHARE,
        }: ServerOptions = {},
    ) {
        this.carrierKind = transport;
        this.carrierUrl = url;
        this.audio = engine ?? null;
        this.conn = connection ?? null;
        this.sizing = {
            audioBuses: DEFAULT_AUDIO_BUSES,
            controlBuses: DEFAULT_CONTROL_BUSES,
            maxNodes: DEFAULT_MAX_NODES,
            maxBuffers: DEFAULT_MAX_BUFFERS,
            channels: 2,
            inputChannels: 0,
            taps: DEFAULT_TAPS,
            transports: DEFAULT_TRANSPORTS,
            eventBuses: DEFAULT_EVENT_BUSES,
            ...sizing,
        };
        this.timeout = timeout;
        this.share = share;
        if (this.scoring) this.latency = 0.0;
        if (latency !== undefined) this.latency = latency;
        this.listener = (addr, args) => this.dispatch({ addr, args });
        if (this.conn) this.openReceiver(this.conn);
    }

    /**
     * Wires the receiving door onto a carrier, once it exists -- from the
     * constructor when one was handed in, else from `boot`/`attach` when the
     * handle opens its own.
     */
    private openReceiver(connection: Connection): void {
        this.recv = new OscReceiver(connection);
        this.recv.add(this.listener);
    }

    /**
     * Opens this handle's carrier, or returns the one it already has.
     *
     * `own` is the difference between the two verbs and is the whole of it: a
     * boot gets an engine of its own (its own `AudioContext`, its own node, bus
     * and buffer space), which keeps its defs in the folders `own` names, an attach the one already running in this page. A
     * socket is neither -- it points at a server this page did not start and
     * cannot, so `boot` refuses it before we get here.
     */
    private async openCarrier(own: string[] | null): Promise<Connection> {
        // A carrier kept from before may have outlived its server -- `quit`
        // stopped it, another client did, the process died. Nothing a *send*
        // does will reveal that (`Connection.gone`), so it is asked here,
        // before this handle talks into it and reports a timeout that names
        // the command instead of the carrier.
        if (this.conn?.gone?.()) {
            if (!this.openedCarrier) {
                throw new ServerError(
                    "the carrier this handle was built with is closed, and a " +
                        "connection made elsewhere is not this handle's to " +
                        "replace -- build a new one and a Server around it.",
                );
            }
            this.dropCarrier();
        }
        if (this.conn) {
            // A `close()` detached the receiving door and left the carrier:
            // re-arm it, or this handle would send and hear nothing back.
            if (!this.recv) this.openReceiver(this.conn);
            return this.conn;
        }
        await loadCore();
        const linked = this.carrierKind === "page" && !this.audio ? workerEngineLink() : null;
        if (this.carrierKind === "ws") {
            this.conn = await OscWsInterface.open(this.carrierUrl);
        } else if (linked !== null) {
            // A worker's page engine, over the link its starter left.
            this.conn = await portConnection(linked);
        } else {
            const found = this.audio ?? (own ? ownEngine({ dataFolders: own }) : pageEngineIfUp());
            if (!found) {
                throw new ServerError(
                    "no engine is running in this page -- attach() is for a " +
                        "server already up, and nothing has booted one here. " +
                        "boot() one instead, which brings up its own.",
                );
            }
            this.onPageEngine = !own && !this.audio;
            this.audio = await found;
            this.conn = await pageConnection(this.audio);
        }
        this.openedCarrier = true;
        this.openReceiver(this.conn);
        return this.conn;
    }

    /**
     * Lets go of the carrier **this handle opened**, so the next `boot` or
     * `attach` opens a new one. A carrier handed to the constructor is left
     * exactly as it was: closing it would end something the caller owns, and
     * reopening it is not something this handle knows how to do.
     *
     * The engine goes with it, when there was one: `quit` closed that
     * `AudioContext` and nothing restarts it, so a handle that kept naming it
     * (`Server.engine`, which a second handle attaches to) would be handing
     * out a dead server.
     */
    private dropCarrier(): void {
        if (!this.openedCarrier) return;
        this.recv?.remove(this.listener);
        this.recv?.stop();
        this.recv = null;
        this.conn?.close();
        this.conn = null;
        this.audio = null;
        this.onPageEngine = false;
        this.openedCarrier = false;
    }

    // ---- coming up, and going down ----

    /**
     * Bring up the server this handle points at, and return `this`.
     *
     * What that means is the **carrier's** to say, exactly as in the reference
     * client, where a socket has a process behind it and an offline interface
     * has nothing to start:
     *
     * - `transport: "page"` brings up an **engine of this handle's own** -- its
     *   own `AudioContext`, its own node, bus and buffer space. So two booted
     *   handles are two servers that share nothing, which is what
     *   `Server().boot()` and `Server(port=57130).boot()` are in the reference
     *   client, and neither needs an id share against the other. The context is
     *   created suspended, so this starts its audio and must be reached from a
     *   gesture (a click handler) like any other;
     * - a score has nothing to start and boots as a no-op rather than an error;
     * - `transport: "ws"` points at a machine this page cannot spawn anything
     *   on, so it refuses and names `attach`, the way the reference client
     *   refuses to boot a handle pointing at another host.
     *
     * **The page's shared engine is not what this returns**, and that is the
     * point of the pair: components on one page belong to one mix, and reaching
     * that one is {@link Server.attach} -- the verb for a server this handle did
     * not start. Booting where one is already up is a second server here rather
     * than the reference's refusal, because a tab can hold several engines
     * where a machine holds one server per port; what does not change is that a
     * boot never silently hands you somebody else's.
     *
     * Then the allocators are reconciled with the server that came up and the
     * handle registers for its pushes, which is what recycles node ids as each
     * `/node_end` arrives.
     *
     * Pair it with {@link Server.quit}, which takes down what this booted;
     * {@link Server.close} only lets go of the carrier.
     */
    async boot({
        reconcile = true,
        notify = true,
        timeout = this.timeout,
        adoptDefault = true,
        project,
    }: ServerBootOptions & {
        /**
         * The project the server is in: a `Project` or its folder in the
         * page's storage. What is sent to it is kept in the project's `defs/`,
         * and the defs the project has are loaded. A page is in none until it
         * says one, and its defs are then kept at the storage's root.
         */
        project?: Project | string | false;
    } = {}): Promise<this> {
        if (this.carrierKind === "page" && !this.conn && !this.audio && workerEngineLink() !== null) {
            // The reference client's refusal to boot where a server already
            // answers: this worker's server is its page's engine, up already.
            throw new ServerError(
                "this worker's server is the engine of the page that started it, which is " +
                    "already running -- attach() to it (or Session.live()), which a worker can.",
            );
        }
        if (this.carrierKind === "ws" && !this.conn) {
            throw new ServerError(
                `this handle points at ${this.carrierUrl} and a page can start nothing ` +
                    "there -- attach() to the server running at that address, or " +
                    "boot() one with the default transport, which brings up an " +
                    "engine in this tab.",
            );
        }
        const connection = await this.openCarrier(await _dataFolders(project));
        if (!connection.boot) {
            throw new ServerError(
                `this carrier goes to ${connection.url ?? "somewhere"} and a ` +
                    "page can start nothing there -- attach() to the server " +
                    "running at that address.",
            );
        }
        await connection.boot();
        this.booted = true;
        if (reconcile) await this.reconcile(timeout);
        if (notify) await this.notify(true, timeout);
        if (adoptDefault) main.server ??= this;
        return this;
    }

    /**
     * Connect this handle to a server **already running**, and return `this`.
     *
     * The other half of `boot`, for the server nobody here started: one on
     * another machine, one launched from a terminal, one another tab owns.
     * Ownership is the difference and it runs through the pair -- this handle
     * did not start that server, so `close` releases the carrier and leaves it
     * standing, and stopping it is `quit`, which it obeys over the wire.
     *
     * Unlike a bare `new Server(...)`, this **verifies**: a carrier open with
     * nothing behind it (a socket that accepts but speaks no OSC, a port wired
     * to an engine that never came up) throws here instead of swallowing every
     * later message. That refusal is the reference client's `attach`, and it is
     * not optional -- it is what the verb is for.
     */
    async attach({
        reconcile = true,
        notify = true,
        timeout = this.timeout,
        adoptDefault = true,
    }: ServerBootOptions = {}): Promise<this> {
        await this.openCarrier(null);
        try {
            await this.queryInfo(timeout);
        } catch (error) {
            if (!(error instanceof ReplyTimeout)) throw error;
            throw new ServerError(
                `no server answers on ${this.connection.url ?? "this carrier"} -- ` +
                    `nothing replied to /server_query within ${timeout}s. ` +
                    "boot() one, or point this handle where one is running.",
            );
        }
        if (reconcile) await this.reconcile(timeout);
        if (notify) await this.notify(true, timeout);
        if (adoptDefault) main.server ??= this;
        return this;
    }

    /**
     * Resize this handle's allocators from what the running server reports
     * (`/server_query`), and return `this`.
     *
     * The constructor sizes them from what it was told, which is the client's
     * *own* picture of the server -- right by construction for one this page
     * booted, a guess for any other. This replaces the guess with the answer,
     * and `boot`/`attach` call it for you.
     *
     * Reconciling **rebuilds** the allocators, so it belongs before anything
     * has been allocated: a handle that has already handed out node ids would
     * hand out the same ones again.
     */
    async reconcile(timeout = this.timeout): Promise<this> {
        this.takeInfo(await this.queryInfo(timeout));
        this.built = {};        // rebuilt against the sizes just read
        return this;
    }

    /** What the server says it is, as this handle goes by it. */
    private takeInfo(info: ServerInfo): void {
        this.sizing = {
            audioBuses: info.audioBuses,
            controlBuses: info.controlBuses,
            maxNodes: info.maxNodes,
            maxBuffers: info.maxBuffers,
            channels: info.channels,
            inputChannels: info.inputChannels,
            taps: info.taps,
            transports: info.transports,
            eventBuses: info.eventBuses,
        };
        this.sampleRate = info.nominalSampleRate;
    }

    /**
     * The rate the server runs at: asked once, and what it says it is from
     * there on ({@link Server.notify}), an application's engine being booted
     * again at another.
     *
     * @internal
     */
    async nominalRate(timeout?: number): Promise<number> {
        if (this.sampleRate === null || this.following === null) {
            this.sampleRate = (await this.queryInfo(timeout)).nominalSampleRate;
        }
        return this.sampleRate;
    }

    // ---- the reply stream ----

    /**
     * One decoded message off the receiver: what a pending request is waiting
     * for, then what `onReply` subscribed to. Decoding happened once, at the
     * door.
     */
    private dispatch(msg: OscMessage): void {
        log.debug("<- %s %s", msg.addr, msg.args);
        for (const p of [...this.pending]) {
            if (p.match(msg)) {
                this.pending.delete(p);
                clearTimeout(p.timer);
                p.resolve(msg);
            }
        }
        for (const handler of [...this.handlers]) handler(msg);
    }

    /**
     * Subscribes to every decoded reply message; returns the unsubscribe.
     *
     * The raw seam under the responders: it sees everything, in arrival order,
     * with no matching of its own. To respond to *one* address, `OscFunc` is
     * the door (`new OscFunc(fn, "/node_end", { recv: server.receiver })`) --
     * it filters by address, sender and arguments, and it is what the reference
     * client offers under the same name.
     */
    onReply(handler: (msg: OscMessage) => void): () => void {
        this.handlers.add(handler);
        return () => this.handlers.delete(handler);
    }

    /**
     * Resolves with the first reply message `match` accepts, or rejects with
     * `ReplyTimeout` after `timeout` seconds (absent: the handle's). Registered
     * *before* whatever send provokes the reply, so a fast server cannot outrun
     * it.
     *
     * This and `requestBatch` are the two places a `timeout` is finally
     * resolved: everything above just passes the argument down.
     */
    awaitReply(
        match: (msg: OscMessage) => boolean,
        timeout?: number,
        what = "a reply",
    ): Promise<OscMessage> {
        const secs = timeout ?? this.timeout;
        return new Promise((resolve, reject) => {
            const entry: Pending = {
                match,
                resolve,
                reject,
                timer: setTimeout(() => {
                    this.pending.delete(entry);
                    reject(new ReplyTimeout(`no ${what} within ${secs}s`));
                }, secs * 1000),
            };
            this.pending.add(entry);
        });
    }

    // ---- raw OSC ----

    /**
     * Sends one message. **A message has no time**: in a bundle it would
     * carry the immediate timetag, and alone it means exactly that. Logical
     * time belongs to the bundle path, which a later milestone brings; use
     * this for what has no place in a timeline -- sending defs, allocating
     * buffers, opening the groups a session is built on.
     */
    sendMsg(addr: string, ...args: MsgArg[]): void {
        log.debug("-> %s %s", addr, args);
        if (this.scoring) {
            // A message has no time, so in a score it lands at the top --
            // which is exactly what "no time" means for a render.
            this.connection.addBundle!(0, [{ addr, args: args.map(oscArg) }]);
            return;
        }
        this.connection.send(encodeMessage(addr, args.map(oscArg)));
    }

    // ---- timed sends: the bundle path ----
    //
    // Where `sendMsg` means "now", these carry a *time*. The time is the
    // running routine's exact logical beat -- yield-accumulated, never
    // wall-clock -- so a sequence stays tight however late the wake-up was, and
    // `latency` is the headroom that absorbs that lateness.

    /**
     * Emits a bundle of messages at `at` (default: the ambient `Moment`) plus
     * `delayBeats`, plus this server's `latency`.
     *
     * Inside a routine the moment is the routine's **exact logical beat** --
     * the yield-accumulated one, never wall-clock -- so a sequence stays tight
     * however late the wake-up was. Outside any routine it is wall-clock now,
     * and the delay reads as seconds.
     *
     * What this adds to a plain OSC bundle is what belongs to *this* server:
     * its `latency`, and scheduling by absolute sample (`/sched_at`) when the
     * clock is anchored to the server's own -- drift-free and exact to the
     * sample. For any other application, `OscDestination` sends standard
     * bundles with the same logical timing.
     */
    sendBundle(
        messages: readonly TimedMessage[],
        { delayBeats = 0, clock, at }: {
            delayBeats?: number;
            clock?: TempoClock;
            at?: Moment;
        } = {},
    ): void {
        const when = (at ?? Moment.current(clock)).at(delayBeats);
        log.debug("-> bundle at beat %s: %s", when.beat ?? when, messages);
        this.sendAt(when, messages);
    }

    /**
     * `sendBundle` at the moment `when`, already resolved. `keep` is whether a
     * transport's player is told what was queued: it keeps the bundles of a
     * pass to send back the releases of what sounds on a re-cue, and the
     * values of a curve are none of those. `pin` is the wall-clock instant a
     * clockless moment counts from, read once by a caller that sends several
     * bundles about one thing -- a note, its release and its curves -- so
     * they keep their distances to the sample rather than to however long the
     * code between them took.
     *
     * @internal
     */
    sendAt(
        when: Moment,
        messages: readonly TimedMessage[],
        { keep = true, pin = null }: { keep?: boolean; pin?: number | null } = {},
    ): void {
        const scheduler = when.clock as {
            schedAxis?: ((secs: number) => number) | null;
            schedTransport?: number;
            schedKeep?: ((sample: number, messages: readonly TimedMessage[]) => void) | null;
        } | null;
        const axis = scheduler?.schedAxis;
        if (axis) {
            // The moment's clock names the **transport** axis: a timeline
            // playing on a server transport stamps every bundle on the
            // transport clock, so a pause freezes the queue with the sound and
            // a locate clears it (`schedClear("transport")`). It is asked
            // first because it is the one axis a caller states outright.
            const sample = axis(when.secs() + this.latency);
            this.sendSchedTransport(sample, messages, scheduler?.schedTransport ?? 0);
            // The player keeps what it queued: a re-cue clears the queue and
            // sends back the releases of the nodes already sounding.
            if (keep) scheduler?.schedKeep?.(sample, messages);
            return;
        }
        if (this.scoring) {
            // NRT: seconds of the run's logical time -- the moment's beat put
            // through its clock, from that clock's origin on that time.
            const secs = pin === null ? scoreSecs(when) : pin + when.secs();
            this.connection.addBundle!(secs, toBundle(messages));
            return;
        }
        const timebase = when.clock?.timebase;
        if (timebase instanceof SampleClockTimebase) {
            // Anchored to the server's sample clock: schedule by absolute
            // sample. The seconds->sample rounding is the core's, shared with
            // the server.
            const origin = when.clock!.pacingOrigin ?? 0;
            this.sendSched(
                timebase.sampleAt(origin + when.secs() + this.latency),
                messages,
            );
            return;
        }
        const instant = pin === null ? when.instant() : pin + when.secs();
        this.sendTimetagged(instant + this.latency, messages);
    }

    /**
     * Emits a bundle at wall-clock now + `delaySecs` (+ `latency`), ignoring
     * whatever clock is in flight -- the **clockless** entry point to
     * `sendBundle`, for a delay that is a duration in seconds rather than a
     * position in the music.
     */
    sendBundleAfter(delaySecs: number, messages: readonly TimedMessage[]): void {
        this.sendBundle(messages, { at: new Moment(null, delaySecs) });
    }

    private sendTimetagged(unixSecs: number, messages: readonly TimedMessage[]): void {
        this.connection.send(encodeBundle(unixSecs, toBundle(messages)));
    }

    /**
     * `/sched_at <absolute sample> <packet>`: the sample-exact path. The inner
     * bundle is immediate -- the outer command's own target carries the time.
     */
    private sendSched(sample: number, messages: readonly TimedMessage[]): void {
        this.sendMsg("/sched_at", ["h", sample], [
            "b",
            encodeImmediateBundle(toBundle(messages)),
        ]);
    }

    /**
     * `/sched_atTransport` without waiting for its `/done`: a plan is many
     * bundles, and a round trip each would pace the planning by the network
     * (`schedAtTransport` is the awaiting spelling).
     *
     * @internal
     */
    sendSchedTransport(
        sample: number,
        messages: readonly TimedMessage[],
        transport = 0,
    ): void {
        this.sendMsg("/sched_atTransport", ["i", transport], ["h", Math.round(sample)], [
            "b",
            encodeImmediateBundle(toBundle(messages)),
        ]);
    }

    /**
     * Drops what is queued: with no `axis` every pending timed bundle on this
     * server (`/sched_clear`, the panic button), and with `"transport"` **one
     * transport's queue alone** -- `transport`, or this handle's own (0 on a
     * server, see `transportAt`).
     *
     * The scoped form is what re-cueing after a locate needs: a transport's
     * clock does not jump, so bundles queued for the position that was left
     * would sound at it, while the bare form would take every other client's
     * score with them.
     */
    schedClear(axis?: "transport", transport?: number): this {
        if (axis === undefined) this.sendMsg("/sched_clear");
        else if (axis === "transport") {
            this.sendMsg("/sched_clear", "transport", ["i", transport ?? this.transportId]);
        }
        else throw new Error(`schedClear: the axis is "transport" or nothing, not ${axis}`);
        return this;
    }

    /**
     * Plays an `Event` as OSC: a note as `/synth_new`, then its release
     * (`gate 0` when the event releases by gate, else `/node_free`) after the
     * sustain; an `"osc"` event as its message. The OSC side of the event's
     * double dispatch. Returns the synth's node id, or `null` for a rest or a
     * message. A `"midi"` event is refused: it has no OSC spelling.
     *
     * One timing path, whatever the context. Both messages go out as timed
     * bundles at the ambient `Moment`: inside a routine that is its exact
     * logical beat, so a sequence stays sample-tight; outside any clock it is
     * wall-clock now, and the sustain reads as seconds -- so a single
     * `new Event().play(server)` sounds now and frees itself with no clock at
     * all.
     */
    playEvent(event: Event): number | null {
        const kind = event.get("type") ?? "note";
        if (kind === "rest") return null;
        if (kind === "osc") {
            const args = (event.get("args") ?? []) as MsgArg[];
            this.sendBundle([[String(event.get("addr")), ...args]]);
            return null;
        }
        if (kind === "midi") {
            throw new TypeError(
                "a midi event plays on a MIDI destination (a MidiServer), not on one that carries OSC",
            );
        }
        const keys = event.keysData();
        if (typeof keys.instrument === "object" && keys.instrument !== null) {
            return this.playNodeNote(event, keys);
        }
        // A note of a voice that `continues` a node sets it rather than starting
        // one (`seq/patterns/eventpatterns.ts`, `pvoice`).
        const continued = event.get("continues");
        const node = typeof continued === "number" ? continued : this.nodes.alloc();
        // The messages are the core's render of the event, so every client
        // starts and ends a note with the same ones.
        const synth = synthRender(keys, node);
        const when = Moment.current();
        // Outside any clock the wall is read once, for the note, its release
        // and its curves alike.
        const pin = when.clock === null ? this.curves.wall() : null;
        // **Its curves' first values go in the bundle that makes it**, so a
        // control a curve drives never sounds the value the event was written
        // with; the rest follow from the emitter, a stretch at a time.
        const first = this.curves.note(node, when, event, synth.sustain, pin);
        const start = taggedMessage(synth.start);
        log.debug("-> note at beat %s: %s", when.beat, start.slice(0, 3));
        this.sendAt(when, [start, ...first], { pin });
        // A `held` note has no release: the next note of its voice continues it.
        if (synth.release.length > 0) {
            this.sendAt(when.at(synth.sustain), [taggedMessage(synth.release)], { pin });
        }
        this.curves.follow(node);
        return node;
    }

    /** The last note id `playEvent` gave a note on a node. */
    #lastNote = 0;

    /**
     * A note whose instrument is a node (`{ node: id }`, a `Voices` node or a
     * plugin's): its note-on given to that node, identified by a note id of
     * this handle's, and its note-off at its sustain -- the core's render, as
     * for a synth. The id is written on the event as `noteId`, which is what a
     * voice's next note joins and what `free` and `release` end; the node is
     * returned.
     */
    private playNodeNote(event: Event, keys: Record<string, unknown>): number {
        if (event.get("automation")) {
            throw new TypeError(
                "a note on a node carries no curves: a curve sets a control of a synth, "
                    + "and the node's voices are not one",
            );
        }
        this.#lastNote = (this.#lastNote % 0x7fffffff) + 1;
        const noteId = this.#lastNote;
        const rendered = nodeNoteRender(keys, noteId);
        const when = Moment.current();
        const pin = when.clock === null ? this.curves.wall() : null;
        this.sendAt(when, [taggedMessage(rendered.start)], { pin });
        if (rendered.release.length > 0) {
            this.sendAt(when.at(rendered.sustain), [taggedMessage(rendered.release)], { pin });
        }
        event.set({ noteId });
        return (keys.instrument as { node: number }).node;
    }

    /**
     * Writes events on event bus `bus` (`/bus_event`): whatever reads it -- a
     * `Voices` node or a plugin's node whose `notes` names it -- plays them.
     * Each event is an object: `{ kind: "note_on", channel: 0, key: 60,
     * velocity: 0.8, note_id: 1 }`, then `note_off`, `choke`, `expression`,
     * `controller`, `bend`, `pressure` and `program`; a note-on that `joins` a
     * sounding note's id goes on in its voice. They go out at the ambient
     * moment, so inside a routine at its logical beat.
     */
    busEvent(bus: number, ...events: Record<string, unknown>[]): this {
        const payload = events.length === 1 ? events[0] : events;
        this.sendBundle([["/bus_event", ["i", Math.trunc(bus)], JSON.stringify(payload)]]);
        return this;
    }

    #curves: CurveEmitter | null = null;

    /**
     * **What sends the curves of the events this server plays** -- a
     * `CurveEmitter`, made on first use. `playEvent` hands it every note and
     * `playAutomation` a channel's curve; a page reads nothing off it.
     */
    get curves(): CurveEmitter {
        this.#curves ??= new CurveEmitter(this);
        return this.#curves;
    }

    /**
     * Plays an `Automation` as **a channel's curve**: from now on it sets the
     * control it names (`{ control: "amp" }`, or `{ bend: true }` for the
     * pitch) on the notes of its channel (`channel` in its target, counted
     * from 0; without it, every channel) -- those sounding and those to come
     * -- and holds its last value past its end. Its points are in beats from
     * the moment it is played.
     *
     * A note's own curve over the same control wins, and a bend adds to the
     * note's own. It reaches the notes played on **the clock it is played
     * on**: inside a routine that is the routine's clock, and outside any the
     * default one, the clock a pattern plays on.
     *
     * Returns what `CurveEmitter.stop` takes; `Automation.stop` is the door a
     * page uses.
     */
    playAutomation(curve: { write(): { target?: unknown; points?: unknown[] } }): number {
        let when = Moment.current();
        if (when.clock === null) {
            const clock = main.playClock();
            when = new Moment(clock, clock.beats());
        }
        const written = curve.write();
        return this.curves.play(written.target, written.points ?? [], when);
    }

    /**
     * Sends `addr` and resolves with the first reply whose address is in
     * `expect`. `cmd` additionally requires the reply's first argument to
     * name that command, which is what makes concurrent requests safe (the
     * server echoes the command in `/done`/`/fail`). `match`, a predicate over
     * a reply's arguments, filters the replies `expect` lets through -- for an
     * answer whose address other messages share, like the transport pushes.
     */
    async request(
        addr: string,
        args: MsgArg[] = [],
        {
            expect,
            cmd,
            match,
            timeout,
        }: {
            expect: readonly string[];
            cmd?: string;
            match?: (args: OscMessage["args"]) => boolean;
            timeout?: number;
        },
    ): Promise<OscMessage> {
        // **A refused query is an error, not a silence**: the server said
        // why, and waiting out the timeout would only lose it. A caller that
        // lists `/fail` itself reads it as an answer.
        const refused = (msg: OscMessage) =>
            msg.addr === "/fail" && !expect.includes("/fail") && msg.args[0] === addr;
        const reply = this.awaitReply(
            (msg) =>
                refused(msg) ||
                (expect.includes(msg.addr) &&
                    (cmd === undefined || msg.args[0] === cmd) &&
                    (match === undefined || msg.addr === "/fail" || match(msg.args))),
            timeout,
            `reply to ${addr}`,
        );
        this.sendMsg(addr, ...args);
        const msg = await reply;
        if (refused(msg)) {
            throw new CommandError(`${addr} failed: ${String(msg.args[1] ?? msg.args)}`);
        }
        return msg;
    }

    /**
     * Sends `addr` and collects every `reply` message until the batch's
     * `/done` terminator -- the shape the introspection queries take, whose
     * result is a variable number of messages.
     */
    requestBatch(
        addr: string,
        args: MsgArg[] = [],
        { reply, timeout }: { reply: string; timeout?: number },
    ): Promise<OscMessage[]> {
        const secs = timeout ?? this.timeout;
        return new Promise((resolve, reject) => {
            const collected: OscMessage[] = [];
            const timer = setTimeout(() => {
                unsubscribe();
                reject(new ReplyTimeout(`no reply to ${addr} within ${secs}s`));
            }, secs * 1000);
            const unsubscribe = this.onReply((msg) => {
                if (msg.addr === reply) {
                    collected.push(msg);
                } else if (msg.addr === "/done" && msg.args[0] === addr) {
                    clearTimeout(timer);
                    unsubscribe();
                    resolve(collected);
                } else if (msg.addr === "/fail" && msg.args[0] === addr) {
                    clearTimeout(timer);
                    unsubscribe();
                    reject(new CommandError(`${addr} failed: ${msg.args.join(" ")}`));
                }
            });
            this.sendMsg(addr, ...args);
        });
    }

    /**
     * Sends `addr` and awaits its `/done`, throwing `CommandError` on
     * `/fail`. The shape every asynchronous command answers with.
     */
    async command(
        addr: string,
        args: MsgArg[],
        timeout?: number,
    ): Promise<OscMessage> {
        if (this.scoring) {
            // Nothing answers a score. The command still goes in -- it is part
            // of the take -- and the confirmation this call is named for
            // simply does not exist offline.
            this.sendMsg(addr, ...args);
            return { addr: "/done", args: [addr] };
        }
        const msg = await this.request(addr, args, {
            expect: ["/done", "/fail"],
            cmd: addr,
            timeout,
        });
        if (msg.addr === "/fail") {
            throw new CommandError(`${addr} failed: ${msg.args.slice(1).join(" ")}`);
        }
        return msg;
    }

    /**
     * `sync`, but a `/fail` from the work being waited on ends the wait instead
     * of being dropped.
     *
     * This is what a **batched** async send needs. Awaiting each command's own
     * `/done` costs one round trip per command, which is what makes a chunked
     * bulk write (`Buffer.setSamples`) slow in proportion to its length rather
     * than its size; firing the batch and closing it with one barrier costs one
     * round trip for the whole of it. What that would otherwise give up is the
     * error, since a chunk's `/fail` arrives while nobody is listening -- so the
     * barrier listens for both, and the first one wins.
     */
    async barrier(timeout?: number): Promise<void> {
        const id = ++this.syncCounter;
        if (this.scoring) return;
        const reply = this.awaitReply(
            (msg) =>
                msg.addr === "/fail" ||
                (msg.addr === "/server_sync.reply" && msg.args[0] === id),
            timeout,
            `/server_sync.reply ${id}`,
        );
        this.sendMsg("/server_sync", ["i", id]);
        const msg = await reply;
        if (msg.addr === "/fail") {
            throw new CommandError(
                `${msg.args[0] ?? "a command"} failed: ${msg.args.slice(1).join(" ")}`,
            );
        }
    }

    /**
     * The async barrier (scsynth `/server_sync`): resolves only once every async
     * command sent earlier -- def compiles, buffer jobs -- has completed.
     * Returns the id used.
     */
    /**
     * **The server's seed**: with `value`, reseeds the server's random
     * generators from it (`/server_seed`), so the same seed and the same
     * commands at the same times give the same samples; without, asks for the
     * seed in force -- the one a server booted from entropy printed, and the
     * way to have that take again. Resolves to the seed.
     *
     * Reseeding resolves at once, with no answer awaited; asking awaits the
     * reply. In a timed bundle the reseed happens at the bundle's time, and in
     * a score at the event's. A seed is a 64-bit integer and travels as a
     * decimal string.
     */
    async seed(value?: number | bigint, timeout?: number): Promise<bigint> {
        if (value !== undefined) {
            const seed = BigInt(value);
            this.sendMsg("/server_seed", ["s", seed.toString()]);
            return seed;
        }
        const reply = this.awaitReply(
            (msg) => msg.addr === "/server_seed.reply",
            timeout,
            "/server_seed.reply",
        );
        this.sendMsg("/server_seed");
        const msg = await reply;
        return BigInt(String(msg.args[0]));
    }

    async sync(timeout?: number): Promise<number> {
        const id = ++this.syncCounter;
        // A score is not concurrent: everything in it is already ordered by
        // the time it carries, so the barrier has nothing to wait for.
        if (this.scoring) return id;
        const reply = this.awaitReply(
            (msg) => msg.addr === "/server_sync.reply" && msg.args[0] === id,
            timeout,
            `/server_sync.reply ${id}`,
        );
        this.sendMsg("/server_sync", ["i", id]);
        await reply;
        return id;
    }

    /**
     * Renders the score this handle accumulated (a **score carrier** only).
     *
     * The one surface where an offline `Server` differs from a live one, and
     * it is not a command: nothing is sent, the score is handed to the
     * engine's own renderer and the samples come back. `Session.render` drains
     * the clock first and then calls this.
     *
     * Schedule a closing bundle -- freeing the root group, or whatever ends the
     * session -- so the render has a defined length: it stops when the score
     * does, and commands do not sound.
     */
    async render(options: RenderOptions = {}): Promise<RenderStats> {
        const connection = this.connection;
        if (!(connection instanceof OscNrtInterface)) {
            throw new TypeError(
                "render() needs a Server opened over a OscNrtInterface "
                    + "(Session.nrt() builds one)",
            );
        }
        const { _renderScore } = await import("../../render.ts");
        return _renderScore(connection.score.bytes(), options);
    }

    // ---- definitions ----

    /**
     * Removes defs from the server's def table by name (`/def_free`).
     *
     * A def is not freed by itself: in use it is *overwritten* by sending
     * another under the same name. This is the table's own command, for
     * reclaiming what a session no longer names.
     */
    freeDef(...names: string[]): void {
        this.sendMsg("/def_free", ...names);
    }

    // ---- bulk sizing ----

    /**
     * Samples per bulk round trip **for this carrier**: a carrier bounded by
     * one fixed-size delivery -- a datagram, the page's shared ring -- keeps the
     * classic 1024; a stream carrier uses the frame ceiling the server
     * advertises (`/server_query`, queried once and cached), minus headroom for
     * the reply's OSC envelope. A server that does not answer leaves the
     * conservative number too.
     *
     * Which of the two a carrier is is the carrier's own answer
     * (`Connection.stream`), never a list of types here -- and it is what
     * decides whether a reply comes back at all: the ring drops one it cannot
     * hold, silently, so a chunk sized from a stream's ceiling reads nothing on
     * a page.
     */
    async bulkChunk(timeout?: number): Promise<number> {
        if (!this.connection.stream) return 1024;
        if (this.maxFrame === null) {
            try {
                this.maxFrame = (await this.queryInfo(timeout)).maxFrame;
            } catch (error) {
                if (!(error instanceof ReplyTimeout)) throw error;
                return 1024; // no reply: stay conservative, retry next call
            }
        }
        return Math.max(1024, Math.floor((this.maxFrame - 256) / 4));
    }

    // ---- server control ----

    /**
     * The live counters (`/server_status`) as a {@link ServerStatus}: what is
     * playing, what is loaded, and what the audio thread is spending.
     *
     * Structured, like every other reply this client hands back: the field
     * order is the protocol's business, not the caller's.
     * `formatServerStatus` reads it out.
     *
     * The peak DSP load is the worst block **since the previous call**, so two
     * readers polling the same server each reset the other's window.
     *
     * A server with no clock -- an engine in a page -- reports the three timed
     * figures as `null`: it cannot say what a block cost, and zero would read
     * as idle.
     */
    async status(timeout?: number): Promise<ServerStatus> {
        const msg = await this.request("/server_status", [], {
            expect: ["/server_status.reply"],
            timeout,
        });
        const at = (i: number): number => Number(msg.args[i]);
        // A nil is a figure the server has no value for, not a zero.
        const timed = (i: number): number | null => (msg.args[i] === null ? null : at(i));
        return {
            ugens: at(0),
            synths: at(1),
            groups: at(2),
            defs: at(3),
            avgCpu: timed(4),
            peakCpu: timed(5),
            nominalSampleRate: at(6),
            actualSampleRate: at(7),
            lateBlocks: msg.args.length > 8 ? timed(8) : 0,
            starvedSamples: msg.args.length > 9 ? at(9) : 0,
            outputLatency: msg.args.length > 10 ? timed(10) : null,
            inputLatency: msg.args.length > 11 ? timed(11) : null,
        };
    }

    /**
     * Where the server's time is going (`/server_load`): one {@link Load} per
     * role -- the audio block, each DSP worker, the serving turn, the NRT job
     * queue and the Faust compiler.
     *
     * {@link Server.status} answers *is the server keeping up*; this answers
     * *on what*, which is the question a session that has grown heavy
     * actually asks.
     *
     * The server reports seconds **since it booted**, and the `share` of each
     * row is computed here against this `Server`'s previous call -- so two
     * clients polling at once each measure their own interval, unlike the peak
     * in `status`. The first call has no interval and leaves `share` unset;
     * call it twice, a second or so apart, to read a load. `formatLoad` reads
     * the list out.
     *
     * A server with no clock -- an engine in a page -- reports no seconds at
     * all: every row's `busy` is `null` and its `share` unset, and `calls` is
     * what it still knows.
     *
     * @param timeout - how long to wait for the reply, in seconds.
     */
    async load(timeout?: number): Promise<Load[]> {
        const msg = await this.request("/server_load", [], {
            expect: ["/server_load.reply"],
            timeout,
        });
        const uptime = msg.args[0] === null ? null : Number(msg.args[0]);
        const previous = this.lastLoad;
        const rows: Load[] = [];
        const count = Number(msg.args[1]);
        for (let i = 0; i < count; i++) {
            const at = 2 + 4 * i;
            const row: Load = {
                role: String(msg.args[at]),
                index: Number(msg.args[at + 1]),
                busy: msg.args[at + 2] === null ? null : Number(msg.args[at + 2]),
                calls: Number(msg.args[at + 3]),
            };
            if (previous && uptime !== null && row.busy !== null) {
                const elapsed = uptime - previous.uptime;
                const was = previous.busy.get(`${row.role} ${row.index}`);
                if (elapsed > 0 && was !== undefined) {
                    row.share = (row.busy - was) / elapsed;
                }
            }
            rows.push(row);
        }
        // A reading with no clock is no baseline for the next one.
        this.lastLoad = uptime === null ? null : {
            uptime,
            busy: new Map(rows.flatMap((r) =>
                r.busy === null ? [] : [[`${r.role} ${r.index}`, r.busy] as [string, number]])),
        };
        return rows;
    }

    /**
     * What the server spent its time on over the next `seconds`, in detail
     * (`/server_profile`): which phase of the block and of the serving turn,
     * which synth and which def, which command, what every reply carried and
     * how long every NRT job ran and waited.
     *
     * {@link Server.load} says which role is busy; this says what inside it,
     * without anybody watching the server while it happens -- start what
     * should be measured, call this, and read the {@link Profile}.
     * `formatProfile` reads it out.
     *
     * It asks the server to time every synth for the window and gives the
     * request back at the end; the timing costs the audio thread two clock
     * reads per synth per block, which is why the server does it only while
     * some client asks. Everything else is counted all along, and the window
     * is the difference between two cumulative reports, so several clients
     * can profile one server at once.
     *
     * A server with no clock -- an engine in a page -- reports no seconds:
     * every `busy` is `null` and the counts are what it still knows.
     *
     * @param seconds - how long to measure.
     * @param timeout - how long to wait for each reply, in seconds.
     */
    async profile(seconds = 5, timeout?: number): Promise<Profile> {
        await this.command("/server_profile", [1], timeout);
        try {
            const first = await this.request("/server_profile", [], {
                expect: ["/server_profile.reply"],
                timeout,
            });
            await new Promise((resolve) => setTimeout(resolve, seconds * 1000));
            const second = await this.request("/server_profile", [], {
                expect: ["/server_profile.reply"],
                timeout,
            });
            return profileDifference(first.args, second.args);
        } finally {
            await this.command("/server_profile", [0], timeout);
        }
    }

    /**
     * Registers (or drops) this client for the server's pushes -- `/node_end`
     * node deaths, `/node_trigger` triggers, `/node_fault` refusals,
     * `/server_device` for an audio device lost, the transport broadcasts.
     * Registering is what lets the node-id registry recycle, and what brings a
     * UGen's refusal to this client's console.
     */
    async notify(flag = true, timeout?: number): Promise<void> {
        if (this.scoring) return; // no pushes to register for, and no ids to recycle
        const reply = this.awaitReply(
            (msg) => msg.addr === "/done" && msg.args[0] === "/server_notify",
            timeout,
            "/done /server_notify",
        );
        this.sendMsg("/server_notify", ["i", flag ? 1 : 0]);
        try {
            await reply;
        } catch (error) {
            if (!(error instanceof ReplyTimeout)) throw error;
            console.warn(
                "clausters: no /done for /server_notify; node ids will not recycle",
            );
            return;
        }
        if (flag) {
            this.recycleNodeIds();
            this.reportFaults();
            this.reportDevice();
            this.followServer();
        }
    }

    private faults: OscFunc | null = null;

    /**
     * Warns on each `/node_fault nodeID kind code sentence` the server pushes:
     * a UGen refused what it was given (a convolution kernel it cannot use
     * whole, a combiner over two windows) and plays silence. The server's
     * console is not where a page's user looks, so its sentence is warned
     * here.
     */
    private reportFaults(): void {
        if (this.faults) return;
        this.faults = new OscFunc(
            (msg) => console.warn(`clausters: node ${msg[1]}: ${msg[4]}`),
            "/node_fault",
            { recv: this.receiver, permanent: true },
        );
    }

    private device: OscFunc | null = null;

    /**
     * Says what became of the server's audio device (`/server_device open
     * sentence`): a warning where another plays, an error where none does.
     */
    private reportDevice(): void {
        if (this.device) return;
        this.device = new OscFunc(
            (msg) => (msg[1] ? console.warn : console.error)(`clausters: ${msg[2]}`),
            "/server_device",
            { recv: this.receiver, permanent: true },
        );
    }

    private following: OscFunc | null = null;

    /**
     * Takes in what the server says it is when that changes: an application's
     * engine booted again tells its clients (`/server_query.reply`, pushed).
     * Its rate and its shape are the new ones from here, the clocks on its
     * samples follow it, and what this client holds keeps its number.
     */
    private followServer(): void {
        if (this.following) return;
        this.following = new OscFunc(
            (msg) => {
                const was = JSON.stringify([this.sizing, this.sampleRate]);
                this.takeInfo(serverInfoOf(msg.slice(1)));
                // the answer to a query of ours says nothing new
                if (JSON.stringify([this.sizing, this.sampleRate]) === was) return;
                const s = this.sizing;
                try {
                    this.ids.reshape(
                        s.maxNodes,
                        s.audioBuses,
                        s.channels,
                        s.inputChannels,
                        s.controlBuses,
                        s.maxBuffers,
                        s.transports,
                        s.eventBuses,
                    );
                } catch (refused) {
                    console.warn(
                        "clausters: the server's shape does not hold the ids this page has, "
                        + `which stay as they were: ${String(refused)}`,
                    );
                }
                this.clock?.refresh();
            },
            "/server_query.reply",
            { recv: this.receiver, permanent: true },
        );
    }

    private recycling: OscFunc | null = null;

    /**
     * Returns a node id to the registry as its `/node_end` arrives -- the
     * side-channel that keeps the client range from exhausting.
     *
     * It is an ordinary `OscFunc` on this server's receiver: the client's own
     * reply handling uses the door it gives a page, rather than a private one
     * beside it.
     */
    private recycleNodeIds(): void {
        if (this.recycling) return;
        this.recycling = new OscFunc(
            (msg) => {
                this.nodes.free(Number(msg[1]));
                this.#curves?.forget(Number(msg[1]));
            },
            "/node_end",
            { recv: this.receiver, permanent: true },
        );
    }

    // ---- the sample clock ----

    /**
     * A timebase on **this server's** sample counter, for a clock that should
     * schedule on the server's own axis instead of a wall-clock timetag.
     *
     * The Server resolves it, because the Server is what knows the carrier:
     *
     * - **in-page** -- the engine runs in this page's `AudioContext`, so one
     *   anchor fixes the integer offset between the two counters and the
     *   sample is then readable synchronously, exactly, with no drift.
     * - **over a socket** -- `/clock_query` round trips feed the core's sample-clock
     *   model, which regresses local time against the server's counter. The
     *   warmup spreads `anchors` round trips `gap` seconds apart (a
     *   regression needs a span, not a burst), and `trackEvery` keeps
     *   anchoring afterwards so the slope stays fresh; `trackEvery: 0` stops
     *   after the warmup.
     *
     * It is what `Session.embed` and `Session.live` make their clocks on by
     * default. It throws for an offline server, which has no sample clock, and
     * when no server answers: a clock's timebase is fixed when it is made, so
     * there is no falling back to wall-clock time afterwards.
     *
     * Hand the result to a clock (`new TempoClock(2, { timebase })`); the
     * clock never talks to a server itself.
     */
    async sampleTimebase(options: {
        timeout?: number;
        warmup?: boolean;
        anchors?: number;
        gap?: number;
        trackEvery?: number;
    } = {}): Promise<Timebase> {
        // **One reader per server**, built on the first call and reused by
        // every one after it. There is a single sample counter to model, so a
        // second model of it is not a second opinion -- it is another carrier,
        // another loop re-anchoring the same number, and another warmup. It
        // also used to be wrong: building a second one closed the first, and
        // every clock already holding that timebase was left reading a closed
        // reader.
        if (this.connection instanceof OscNrtInterface) {
            throw new Error(
                "an offline server has no sample clock: its clocks are on a LogicalTimebase",
            );
        }
        const { warmup = true, anchors = 5, gap = 0.05, trackEvery = 0.5 } = options;
        let clock: ServerSampleClock;
        try {
            clock = await this.sampleClock({ timeout: options.timeout });
        } catch (error) {
            if (!(error instanceof ReplyTimeout)) throw error;
            throw new Error(
                "no server answered the sample clock (no /clock_query reply). A clock's "
                + "timebase is fixed when it is made, so it cannot fall back to wall-clock "
                + "time afterwards: open the server first, or make the session with "
                + "timebase: new MonotonicTimebase()",
            );
        }
        if (!clock.tracking) {
            if (warmup) await clock.warmup(anchors, gap);
            clock.track(trackEvery);
        }
        return clock.timebase();
    }

    /**
     * **This server's** sample-clock reader: an `EmbedSampleClock` when the
     * engine is in this page (it reads the counter directly -- no socket, no
     * round trips), otherwise a `WsSampleClock` tracking it over the
     * connection. Its `timebase()` is what a clock is made on to schedule on
     * the server's own axis; {@link Server.sampleTimebase} is that, warmed up
     * and tracking.
     *
     * **One reader per server, built on the first call and returned by every
     * one after it.** There is a single sample counter to model, so a second
     * model of it is not a second opinion -- it is another carrier, another
     * loop re-anchoring the same number, and another warmup. It belongs to the
     * server and is released by {@link Server.close}; `timeout` and `window`
     * configure the reader the **first** call builds. It rejects when no
     * server answers `/clock_query`.
     */
    async sampleClock(options: { timeout?: number; window?: number } = {}): Promise<ServerSampleClock> {
        if (this.clock === null) this.clock = await sampleClockOf(this, options);
        return this.clock;
    }

    /**
     * Closes this server's shared sample-clock reader, if it built one, and
     * forgets it -- the next {@link Server.sampleTimebase} builds a fresh one.
     *
     * Called by {@link Server.close}. A clock never calls it: the reader
     * belongs to the server and other clocks may still be reading it.
     */
    releaseSampleClock(): void {
        this.clock?.close();
        this.clock = null;
    }

    /**
     * The one sample clock this server is tracked by, once one is built, and
     * shared by every clock locked to it. Released by
     * {@link Server.releaseSampleClock}.
     */
    private clock: ServerSampleClock | null = null;

    /**
     * Frees every node on the server, leaving it running and empty
     * (`/group_deepFree` on the root group) -- sclang's `CmdPeriod`.
     *
     * The panic button, and the one that keeps the most: whatever is sounding
     * stops, while the server holds on to its defs and buffers. {@link quit} is
     * the heavier one (the server stops), {@link close} the client-side one
     * (this end lets go).
     */
    freeAll(): void {
        this.sendMsg("/group_deepFree", ROOT_NODE_ID);
    }

    /**
     * **Silences the server**, leaving it running: every transport stopped,
     * every timed bundle still queued dropped ({@link schedClear}), every node
     * freed ({@link freeAll}), and the curves this handle was sending
     * forgotten. Returns `this`.
     *
     * {@link freeAll} alone is not silence: a bundle already queued -- the
     * {@link latency} ahead of every played event, a `/sched_at`, a
     * transport's plan -- makes a node a moment later, and a rolling transport
     * goes on making them. Like {@link freeAll} it reaches the whole server, so
     * another client's sound stops too. What plays from this page's clocks is
     * the session's to stop: `Session.panic` does both.
     */
    panic(): this {
        this.#curves?.clear();
        if (this.scoring) return this;      // an offline score has nothing sounding to stop
        for (let transport = 0; transport < this.sizing.transports; transport++) {
            this.sendMsg("/transport_stop", ["i", transport]);
        }
        this.schedClear();
        this.freeAll();
        return this;
    }

    /**
     * Stop the server -- the pair of {@link Server.boot}, and the verb for a
     * server this page did not start either.
     *
     * `/server_quit` goes out first, which is the whole story for a server
     * listening on a socket: it obeys whoever sends it. Then the carrier is
     * asked to take its own server down, because the page's engine is not a
     * process listening for anything -- it *is* the server, so stopping it is
     * closing its `AudioContext`, and nothing restarts it.
     *
     * {@link Server.close} is the other end **for a server this page does not
     * own**: it lets the handle go and leaves the server standing. On one this
     * handle booted, `close` stops it too.
     *
     * **The server's answer is waited for**: one that will not stop -- the
     * engine a GUI host's applications play on, which runs as long as its
     * host -- answers `/fail`, and this rejects with a `CommandError`
     * carrying its reason, leaving the server and this handle as they were.
     * No answer within the timeout is taken as stopping.
     */
    async quit(): Promise<void> {
        if (!this.scoring) {
            try {
                await this.request("/server_quit", [], { expect: ["/done"], cmd: "/server_quit" });
            } catch (error) {
                if (!(error instanceof ReplyTimeout)) throw error;
            }
        }
        NotesPlayback.forgetAll(this);
        if (this.scoring) this.sendMsg("/server_quit");
        await this.connection.quit?.();
        this.booted = false;
        // The carrier went with it: its other end has stopped, and a page
        // cannot find that out by sending. Dropping it here is what lets this
        // same handle `boot()` again on the next line -- the reference
        // client's `Server.quit` does exactly this, for the same reason.
        this.dropCarrier();
    }

    /**
     * Detaches this server from its connection. Pending requests reject, and
     * a **shared in-page engine keeps running** -- it is the page's, not this
     * handle's to stop.
     *
     * The carrier follows the same ownership rule as everything else here: one
     * this handle opened (in `boot` or `attach`) is released, so the handle is
     * a handle again and can `attach()` somewhere; one **handed to the
     * constructor** is left open, because it is the caller's. Either way this
     * handle is usable afterwards.
     *
     * **And, if this handle {@link Server.boot}-ed the server, stops it** --
     * the same rule the reference client's `Server.close` follows for the
     * process it launched. Ownership is what separates the two endings: an
     * attached handle lets go and the server stands, a booted one takes its
     * engine with it. {@link Server.quit} is the verb that stops a server this
     * page does not own.
     */
    close(): void {
        NotesPlayback.forgetAll(this);
        if (this.booted) {
            this.booted = false;
            this.sendMsg("/server_quit");
            void this.connection.quit?.();
        }
        this.releaseSampleClock();   // the reader every locked clock shared
        this.recycling?.free();
        this.recycling = null;
        this.faults?.free();
        this.faults = null;
        this.recv?.remove(this.listener);
        this.recv?.stop();
        // Let go of a carrier this handle opened, so the handle is a handle
        // again -- `attach()` on it opens a new conversation instead of
        // reusing a door that was just shut. One handed to the constructor is
        // the caller's and stays open, which is what this verb has always
        // promised; `openCarrier` re-arms the receiving door on it.
        this.dropCarrier();
        this.recv = null;
        for (const p of this.pending) {
            clearTimeout(p.timer);
            p.reject(new ReplyTimeout("the server was closed"));
        }
        this.pending.clear();
        this.handlers.clear();
    }
}

// Mixin composition: the queries and the stream subscriptions are grouped in
// their own modules but are still `Server`'s own methods, exactly as the
// Python package's mixins are -- copying the prototypes is what makes
// `server.queryTree(...)` the same call it was before the split.
for (const mixin of [
    ServerQueries, ServerStreams, ServerTransport, ServerMidi, ServerRecording,
]) {
    for (const name of Object.getOwnPropertyNames(mixin.prototype)) {
        if (name === "constructor") continue;
        const descriptor = Object.getOwnPropertyDescriptor(mixin.prototype, name);
        if (descriptor) Object.defineProperty(Server.prototype, name, descriptor);
    }
}
