// The carrier seam: one connection interface, two carriers.
//
// Everything the client builds (defs, sequencing, the GUI driver) sits above
// `Connection` and never names a transport -- the same rule the Python client
// keeps ("only a Server object knows the connection"). The two carriers:
//
// - `OscWsInterface` -- a browser `WebSocket` to a `--ws` clausters server
//   (default port 57120): the remote/native-server carrier, one OSC packet
//   per binary frame (the server's WS wire format). Also works under node,
//   whose global `WebSocket` speaks the same standard API.
// - `pageConnection()` -- the in-page engine: the audio server compiled to
//   wasm in this page's AudioWorklet, reached through the per-page
//   `server()` singleton. No process, no socket.
// - `portConnection()` -- the same engine from **another realm**, a worker
//   the page handed a link to (`ClaustersServer.link`): the worker has no
//   `AudioContext` of its own, so it speaks to the worklet over a port.
//
// Beside the two carriers there is a third thing shaped like one and going
// nowhere: `OscNrtInterface`, which **writes time instead of waiting for it**.
// It accumulates what a `Server` would have sent as a timestamped score for an
// offline render, which is why it declares a `timeMode` -- a live carrier
// stamps a bundle with the wall clock, a score with seconds from the render's
// start. The Python client's `OscNrtInterface`, at this client's seam.

import { loopback, pageFolder, underNode } from "./files.ts";
import { encodeScore, encodeScoreBundle, encodeScoreBundleOf, oscArg } from "./osc.ts";
import type { BundleMessage, MsgArg, OscArg } from "./osc.ts";
import { server } from "../engine/server.ts";
import type { ClaustersServer, LinkMessage } from "../engine/server.ts";

/**
 * A synchronous view of a server's sample counter -- what a sample-locked
 * clock paces against and a `/sched_at` target is computed from.
 */
export interface SampleClock {
    /** The server's current sample, read with no round trip. */
    sample(): number;
    /** The rate that counter advances at. */
    sampleRate: number;
}

/** A duplex OSC byte pipe to an audio server. */
export interface Connection {
    /**
     * What a time on this carrier *means*, and so how a `Server` stamps what
     * it emits: `"unix"` (absent, the default) is the wall clock a live
     * server reads as an NTP timetag; `"score"` is seconds from the start of
     * an offline render. The one thing above the seam that varies with the
     * carrier, and it varies because time itself does.
     */
    readonly timeMode?: "unix" | "score";
    /**
     * Where this carrier goes, when it goes anywhere addressable -- a socket's
     * URL. The in-page engine and a score have none, and the receiving door
     * reads them as `"page"`: it is what a responder filtering by sender
     * (`OscFunc`'s `src`) compares, a browser having no `(host, port)` to
     * offer.
     */
    readonly url?: string;
    /**
     * Whether a packet on this carrier is free of the datagram ceiling. A
     * stream (a WebSocket, a TCP socket) frames its own packets, so a bulk
     * round trip can use the server's whole frame ceiling; a carrier bounded
     * by one fixed-size delivery -- a datagram, the page's shared ring -- must
     * stay under it and keeps the classic chunk.
     *
     * Read by `Server.bulkChunk`, which is why it is a capability here rather
     * than a list of carrier types there: a carrier that module never heard of
     * answers the question for itself. The reference client's
     * `OscInterface.stream`.
     */
    readonly stream?: boolean;
    /**
     * Accumulates a bundle at `secs` from the render's start -- a score
     * carrier's structured entry point, and the reason a score never has to
     * decode bytes to learn when they were meant to happen. Live carriers
     * leave it out.
     */
    addBundle?(secs: number, messages: readonly BundleMessage[]): void;
    /** Sends one complete OSC packet. */
    send(packet: Uint8Array): void;
    /** Subscribes to every reply packet. */
    addReply(listener: (packet: Uint8Array) => void): void;
    removeReply(listener: (packet: Uint8Array) => void): void;
    /** Releases the carrier (never stops the shared in-page engine). */
    close(): void;
    /**
     * Whether the process at the other end opens the files this program does:
     * what decides that a relative path is sent absolute. A carrier that
     * leaves it out sends it as typed, which is a page's, since a page reads it
     * from its storage's root as the other end does, and a score's, which is rendered where it is run.
     */
    sharesFiles?(): boolean;
    /**
     * Whether the other end is **gone** -- the socket closed, the engine
     * stopped -- so this carrier reaches nothing and never will again.
     *
     * Asked rather than required: a carrier that cannot tell leaves it out and
     * is assumed live, the way the reference client's event loop asks a source
     * whether its peer is `gone` and keeps the ones that do not answer.
     *
     * It exists because **a send cannot find this out**. A closed WebSocket
     * takes a packet and drops it; a dead audio context takes one into a
     * worklet nobody renders; the reference client's TCP socket accepts one
     * whole send into the kernel's buffer before it starts raising. In every
     * case the first command after the end vanishes and the reply times out
     * naming the command rather than the carrier. `Server.boot`/`attach` ask
     * this before reusing a carrier they kept, so a handle whose server
     * stopped opens a new one instead of talking into a corpse.
     */
    gone?(): boolean;
    /**
     * Bring up the server this carrier goes to, if bringing one up is
     * something this carrier can do -- what `Server.boot` asks of it.
     *
     * The carrier is what knows, exactly as in the reference client: there a
     * socket has a **process** behind it and `boot` spawns one, while an
     * offline or in-process carrier has nothing to start and boots as a no-op.
     * Here the page's engine is the one that can be brought up (its
     * `AudioContext` starts suspended under the autoplay policy, so this is
     * the resume a gesture pays for), a score has nothing to start, and a
     * socket points at a machine this page cannot spawn anything on -- it says
     * so by leaving this out, and `Server.boot` refuses with `attach` named.
     */
    boot?(): Promise<void>;
    /**
     * Take that server down -- the pair of `boot`, and what `Server.quit` asks
     * of a carrier whose server is not a process listening for `/quit`.
     *
     * A socket leaves it out: `/quit` on the wire is the whole story there,
     * and the server obeys it whoever started it.
     */
    quit?(): Promise<void>;
    /**
     * The server's sample clock, where the carrier *shares* one with it --
     * the in-page engine runs in this page's `AudioContext`, so its counter
     * is readable synchronously and exactly. A socket has no such thing and
     * leaves this out; `Server.sampleTimebase()` then anchors over `/clock_query`
     * instead.
     */
    sampleClock?(): Promise<SampleClock>;
    /**
     * Installs decoded samples straight into a server buffer, where the
     * carrier *shares* memory with the server -- the in-page engine takes a
     * whole file in one call, no `/buffer_getRange.reply` chunking and no OSC envelope per
     * sample. A socket has no such thing and leaves this out; `Buffer.load`
     * then writes the chunks instead. `samples` are interleaved.
     *
     * **It consumes `samples`.** The in-page carrier posts them to the worklet
     * with their buffer in the transfer list -- that is what makes it one copy
     * instead of two -- so the array is detached when this returns and belongs
     * to nobody. Pass something built for the call, or a copy: a caller's own
     * array must never come straight in here (`Buffer.fromSamples` slices for
     * exactly this reason).
     */
    bulkLoad?(
        bufnum: number,
        channels: number,
        sampleRate: number,
        samples: Float32Array,
    ): Promise<void>;
}

/**
 * A carrier over a WebSocket. Each OSC packet -- message or bundle -- goes out
 * as one binary WebSocket message and replies arrive the same way, the framing
 * the server's WebSocket listener expects: the frame *is* the packet boundary,
 * so there is no length prefix. Open one with `OscWsInterface.open(url)`
 * against a server started with `--ws`; a `Server` built with
 * `transport: "ws"` opens its own. `wss://` (TLS) is out of scope.
 */
export class OscWsInterface implements Connection {
    private socket: WebSocket;
    private listeners = new Set<(packet: Uint8Array) => void>();

    /** A WebSocket frames its own packets: no datagram ceiling to stay under. */
    readonly stream = true;

    /** The socket's URL -- what a receiver reports as this carrier's `src`. */
    get url(): string {
        return this.socket.url;
    }

    private constructor(socket: WebSocket) {
        this.socket = socket;
        socket.addEventListener("message", (event: MessageEvent) => {
            const dispatch = (bytes: Uint8Array) => {
                for (const listener of [...this.listeners]) listener(bytes);
            };
            if (event.data instanceof ArrayBuffer) {
                dispatch(new Uint8Array(event.data));
            } else if (typeof Blob !== "undefined" && event.data instanceof Blob) {
                event.data.arrayBuffer().then((b) => dispatch(new Uint8Array(b)));
            }
        });
    }

    /**
     * Opens a WebSocket to `url` (e.g. `ws://127.0.0.1:57120`), resolving
     * once the handshake completes (sends never race the handshake).
     */
    static open(url: string): Promise<OscWsInterface> {
        return new Promise((resolve, reject) => {
            const socket = new WebSocket(url);
            socket.binaryType = "arraybuffer";
            socket.addEventListener("open", () =>
                resolve(new OscWsInterface(socket)));
            socket.addEventListener("error", () =>
                reject(new Error(`cannot open ${url}`)));
        });
    }

    send(packet: Uint8Array): void {
        // Our packets always sit on a plain ArrayBuffer; the cast bridges
        // TS's `ArrayBufferLike` typed-array generics to WebSocket's input.
        this.socket.send(packet as Uint8Array<ArrayBuffer>);
    }

    addReply(listener: (packet: Uint8Array) => void): void {
        this.listeners.add(listener);
    }

    removeReply(listener: (packet: Uint8Array) => void): void {
        this.listeners.delete(listener);
    }

    close(): void {
        this.socket.close();
    }

    /** A program under node, over a server of its own machine. */
    sharesFiles(): boolean {
        return underNode() && loopback(new URL(this.url).hostname);
    }

    /**
     * Closed or closing -- the socket's own answer, which is the only one
     * there is: `send` on a closed socket throws nothing a caller sees.
     */
    gone(): boolean {
        return this.socket.readyState === WebSocket.CLOSING ||
            this.socket.readyState === WebSocket.CLOSED;
    }
}

/**
 * A {@link Connection} over an engine in this page, which it names: what lets
 * a `Server` built over one say which engine it talks to.
 */
export interface PageConnection extends Connection {
    /** The engine this connection is one client of. */
    readonly engine: ClaustersServer;
}

/**
 * The in-page carrier: a `Connection` over an engine in this tab.
 *
 * Defaults to the page's shared engine, which is what a page wants -- its
 * components play into one mix. Pass one built by `engine()` to carry a client
 * that must not share a node, bus and buffer space with the rest of the
 * document; several such clients in one page is the case this exists for.
 *
 * Closing detaches this connection's listeners; the engine keeps running (it
 * is the page's, or its owner's -- not this connection's to stop).
 */
export async function pageConnection(
    target?: Promise<ClaustersServer> | ClaustersServer,
): Promise<PageConnection> {
    const engine = await (target ?? server());
    const mine = new Set<(packet: Uint8Array) => void>();
    // This connection is one client of the engine, and says so: the server
    // keeps a subscription and a reply queue per client, so two connections
    // over one engine -- or a connection beside the page's GUI host -- must not
    // share a tag or they overwrite each other's `/bus_stream`.
    const peer = engine.claimPeer();
    return {
        engine,
        // The engine is reached over the shared ring, 64 KiB, and a reply the
        // ring cannot hold is dropped rather than split -- so this carrier is
        // bounded exactly as a datagram is, and a bulk round trip keeps the
        // classic chunk instead of the server's stream frame ceiling.
        stream: false,
        send: (packet) => engine.send(packet, peer),
        addReply: (listener) => {
            mine.add(listener);
            engine.addReply(listener, peer);
        },
        removeReply: (listener) => {
            mine.delete(listener);
            engine.removeReply(listener, peer);
        },
        close: () => {
            for (const listener of mine) engine.removeReply(listener, peer);
            mine.clear();
        },
        // The engine is this carrier's other end, so its `AudioContext` is
        // what "gone" means here: `quit` closes it and nothing restarts it.
        // Detaching this connection (`close` above) is not the same thing --
        // the engine goes on rendering for whoever else is on it.
        gone: () => engine.context.state === "closed",
        // What bringing this carrier's server up means in a tab: the engine is
        // already instantiated (asking for the carrier is what instantiated
        // it), and what is *not* running is the audio -- an `AudioContext`
        // starts suspended under the autoplay policy. So this is the resume,
        // and it belongs to a gesture: `Server.boot()` from a click.
        boot: () => engine.resume(),
        // And down: there is no process to signal, the engine *is* the server,
        // so quitting it is closing it. Only a handle that booted it should
        // (`Server.quit`), which is the same ownership rule the reference
        // client's `close` follows.
        quit: () => engine.close(),
        bulkLoad: async (bufnum, channels, sampleRate, samples) => {
            await engine.bufferLoad(bufnum, channels, sampleRate, samples);
        },
        // One round trip pairs the engine's counter with the context's frame
        // counter; their difference is a fixed integer (the engine advances
        // one quantum per render quantum of this very context), so from here
        // the counter is `currentTime` read synchronously -- exact, and drift
        // is not a thing between a clock and itself.
        // The applications' engine may be booted again, on another output of
        // the page's (`engine.node`): the pair is then read again there, and
        // the rate and the counter stay the one before's until it is.
        sampleClock: async () => {
            const anchored = async () => {
                const { context, node } = engine;
                const anchor = await engine.clockAnchor();
                return { context, node, offset: anchor.frame - anchor.sample };
            };
            let held = await anchored();
            let asked: AudioWorkletNode | null = null;
            const now = () => {
                const { node } = engine;
                if (node !== held.node && node !== asked) {
                    asked = node;
                    void anchored().then((read) => {
                        held = read;
                    });
                }
                return held;
            };
            return {
                get sampleRate() {
                    return now().context.sampleRate;
                },
                sample: () => {
                    const { context, offset } = now();
                    return Math.round(context.currentTime * context.sampleRate) - offset;
                },
            };
        },
    };
}

/**
 * The carrier of a client in **another realm**: a worker's connection to an
 * engine of the page that started it, over the port of a link the page made
 * for it ({@link ClaustersServer.link}) and transferred.
 *
 * The page keeps the engine -- its `AudioContext`, its audio, its gesture --
 * and the worker is one client of it, with a tag of its own, speaking to the
 * worklet directly: what it sends and what it hears does not wait for the
 * page's main thread. So it is a server this realm did not start and cannot:
 * it has no `boot` (a `Server` over it `attach`es, as `Session.live(port)`
 * does) and no `quit` (`/quit` on the wire stops the page's engine, as it
 * stops any server). It shares no clock with the engine either, so a
 * `Server` anchors over `/clock_query`, as over a socket.
 *
 * Resolves when the page hands the engine's port over; a link already
 * closed, or one nobody answers within `timeout` seconds, rejects.
 */
export function portConnection(
    port: MessagePort,
    { timeout = 5 }: { timeout?: number } = {},
): Promise<Connection> {
    // A ticket per connection: one port is a door several connections open,
    // and each answer names the one it is for.
    const ticket = ++nextTicket;
    return new Promise((resolve, reject) => {
        let gone = false;
        let opened = false;
        const done = () => {
            clearTimeout(timer);
            if (opened) return;
            port.removeEventListener("message", listen);
        };
        const timer = setTimeout(() => {
            done();
            reject(new Error(`nothing answered on this port within ${timeout}s`));
        }, timeout * 1000);
        const listen = (event: MessageEvent) => {
            const msg = event.data as LinkMessage;
            if (msg.type === "gone") {
                gone = true;
                if (!opened) {
                    done();
                    reject(new Error("what this port was linked to is gone"));
                }
            } else if (msg.type === "port" && msg.ticket === ticket && !opened) {
                opened = true;
                done();
                resolve(linkedConnection(msg.port, () => gone, () => (gone = true)));
            }
        };
        port.addEventListener("message", listen);
        port.start();
        port.postMessage({ type: "open", ticket });
    });
}

let nextTicket = 0;

/** The `Connection` over an engine's own port, once the link handed it over. */
function linkedConnection(
    engine: MessagePort,
    isGone: () => boolean,
    setGone: () => void,
): Connection {
    const listeners = new Set<(packet: Uint8Array) => void>();
    const loads: { resolve: () => void; reject: (error: Error) => void }[] = [];
    engine.onmessage = (event: MessageEvent) => {
        const msg = event.data as
            | { type: "osc"; data: Uint8Array }
            | { type: "buffer_load"; ok: boolean; message?: string }
            | { type: "quit" }
            | { type: "error"; message: string };
        if (msg.type === "osc") {
            const bytes = new Uint8Array(msg.data);
            for (const listener of [...listeners]) listener(bytes);
        } else if (msg.type === "buffer_load") {
            const waiter = loads.shift();
            if (msg.ok) waiter?.resolve();
            else waiter?.reject(new Error(msg.message));
        } else {
            // The engine stopped: a `/quit` or a failure of the audio thread.
            setGone();
            if (msg.type === "error") console.error(`clausters engine: ${msg.message}`);
        }
    };
    return {
        // The engine's ring bounds a packet as the page's own carrier is
        // bounded, so a bulk round trip keeps the classic chunk.
        stream: false,
        send: (packet) => {
            engine.postMessage({ type: "osc", data: packet }, [packet.buffer as ArrayBuffer]);
        },
        addReply: (listener) => {
            listeners.add(listener);
        },
        removeReply: (listener) => {
            listeners.delete(listener);
        },
        close: () => {
            listeners.clear();
            engine.postMessage({ type: "close" });
        },
        gone: isGone,
        // a program that runs in a folder says where its files are
        sharesFiles: () => pageFolder() !== null,
        // The worklet installs the samples as it does the page's: one copy,
        // and the array is the engine's after the call (see `bulkLoad`).
        bulkLoad: (bufnum, channels, sampleRate, samples) =>
            new Promise<void>((resolve, reject) => {
                loads.push({ resolve, reject });
                engine.postMessage(
                    { type: "buffer_load", index: bufnum, channels, sampleRate, data: samples.buffer },
                    [samples.buffer as ArrayBuffer],
                );
            }),
    };
}

// ---- the score: a carrier that writes time instead of waiting for it ----

/**
 * Accumulated NRT bundles, ordered by time, serialized to the binary score
 * (`[i32 len][packet]...`) the offline renderer consumes -- the Python client's
 * `OscScore`, and the server's.
 *
 * An **OSC score**: timed messages for a render, not a symbolic score (the
 * notation `Score` of the engraver); the prefix is what keeps the two apart.
 */
export class OscScore {
    private readonly bundles: { at: number; packet: Uint8Array }[] = [];

    /** How many bundles are in the score. */
    get length(): number {
        return this.bundles.length;
    }

    /**
     * The time of the latest bundle, in seconds -- where a render of this score
     * ends -- or `null` for an empty score.
     */
    get end(): number | null {
        return this.bundles.length === 0 ? null : Math.max(...this.bundles.map((b) => b.at));
    }

    /** Adds one already-encoded bundle, stamped at `at` seconds. */
    add(at: number, packet: Uint8Array): void {
        this.bundles.push({ at, packet });
    }

    /** Drops everything accumulated so far. */
    clear(): void {
        this.bundles.length = 0;
    }

    /**
     * The binary score: every bundle in time order, each framed by its
     * big-endian `i32` byte count. Sorting is stable, so two bundles at the
     * same instant keep the order they were emitted in -- which is what makes
     * a def and the synth that names it land in the right sequence. The core
     * writes it (`encodeScore`).
     */
    bytes(): Uint8Array {
        return encodeScore(this.bundles);
    }
}

/**
 * The offline carrier: instead of sending, it accumulates a timestamped
 * `OscScore` an offline render consumes (`Session.nrt()` builds one; `render()`
 * drains it).
 *
 * There is no server at the other end and nothing ever replies, which is the
 * whole point -- an offline session is written by the same code that plays a live
 * one, and the difference is which carrier the `Server` was opened over.
 */
export class OscNrtInterface implements Connection {
    readonly timeMode = "score";
    readonly score = new OscScore();

    addBundle(secs: number, messages: readonly BundleMessage[]): void {
        this.score.add(secs, encodeScoreBundle(secs, messages));
    }

    /**
     * **Ends the score `tail` seconds after its last bundle**, so what the last
     * event set going -- a note's release, an echo -- is rendered to its end.
     * A render ends a score on its last bundle, and an empty one is how a
     * length is said without doing anything; `0` leaves the score ending
     * where it does. What both `render` and `Session.render` end a take with.
     */
    closeScore(tail: number): void {
        if (tail < 0) throw new RangeError(`tail is a duration, and ${tail} is negative`);
        const end = this.score.end;
        if (end !== null && tail > 0) this.addBundle(end + tail, []);
    }

    /** A message alone has no time, so it lands at the top of the score. */
    sendMsg(addr: string, args: readonly MsgArg[] = []): void {
        this.addBundle(0, [{ addr, args: args.map(oscArg) as OscArg[] }]);
    }

    /**
     * The byte door, for anything that reaches past the structured one: the
     * packet is wrapped in a score bundle at time 0. Nothing in the client
     * takes this path -- `Server` branches on `timeMode` first -- and it exists
     * so a `OscNrtInterface` is a `Connection` in full rather than one with a
     * hole in it.
     */
    send(packet: Uint8Array): void {
        this.score.add(0, encodeScoreBundleOf(0, [packet]));
    }

    /** Nothing ever replies to a score. */
    addReply(): void {}
    removeReply(): void {}
    close(): void {
        this.score.clear();
    }

    /**
     * A score has nothing to start, so booting it is a no-op rather than an
     * error -- the reference client's rule for its own offline and in-process
     * carriers, kept here so `Server.boot()` reads the same against every
     * carrier a session can hold.
     */
    async boot(): Promise<void> {}
    /** ...and nothing to stop. */
    async quit(): Promise<void> {}
}
