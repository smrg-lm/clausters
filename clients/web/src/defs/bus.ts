// Audio and control buses, with client-side allocation.
//
// Mirrors the server's bus model: audio buses (`0..channels` are the hardware
// outputs) and single-float control buses. Like scsynth, the client owns
// allocation; the server just indexes. A `Bus` is a flat
// `(index, channels, rate)` -- only flat data ever leaves for the wire.
//
// Buses are a finite boot-time resource, so each allocator is a registry (the
// core's occupancy map): a freed run is always reusable, adjacent runs
// coalesce, a double free is refused loudly, and exhaustion throws instead of
// wrapping. The allocatable space excludes the hardware outputs at the bottom
// (`reserved`) and the GraphDef private-bus range at the top (the core's
// `graphBusReserved()`, clamped to the space) -- those belong to the server's
// own registry.
//
// The allocators carry no default size of their own: how many buses exist is
// a property of the server, not of this module. The `Server` sizes them from
// its options, and the live counts can be read back with `queryInfo`.
//
// A bus holds the server it was allocated on and owns the commands addressed
// to it: `set`, `get`, `watch` and its own release. The subscriptions over a
// *set* of buses (`/bus_stream`, `/bus_tapStream`) stay on the server, which is
// whose they are -- one per client.

import { AllocationError } from "../errors.ts";
import { IdSpaces, requireCore } from "../base/core.ts";
import type { Server } from "./server/index.ts";
import { resolveServer } from "./wire.ts";

export type BusRate = "audio" | "control";

/**
 * A patch point: where one node writes and another reads.
 *
 * Nodes never connect to each other. They read and write **numbered slots** on
 * the server, and a bus is a run of those slots plus which kind they are. That
 * indirection is what lets a `Synth` be replaced, a whole `Group` be freed, or a
 * def be re-sent without anything downstream noticing: the reader is aimed at a
 * number, not at a node.
 *
 * Two rates, and they are different things:
 *
 * - **Audio** -- a block of samples per channel every block, the signal itself.
 *   Buses `0..outputs` are the hardware outputs, which is why `out(0, ...)` is
 *   what you hear; `audio` allocates above them. Read one with the `in_` UGen,
 *   write one with `out`.
 * - **Control** -- one float, updated per block: a parameter, not a signal. A
 *   slow envelope, a knob, an LFO. Cheap enough to have thousands. Read one with
 *   `inCtl`, and this is the rate `Node.map` binds a control to, so one writer
 *   drives many synths with the client out of the loop.
 *
 * Both are a finite boot-time resource sized by the server's options, so a bus
 * is allocated and `free`d like memory. The `set` / `get` pair works on control
 * buses only -- that is the client writing a parameter directly -- while `watch`
 * opens an audio bus for reading, which is how a scope or a meter sees a signal
 * without a message per frame.
 *
 * One control bus driving three voices at once, which is what `Node.map` is for:
 *
 * ```ts
 * import { Bus, Group, Server, Synth, SynthDef } from "clausters";
 * import { control, out, sine } from "clausters/defs";
 *
 * const s = await new Server().boot();
 * const d = new SynthDef("voice",
 *     out(0, sine(control("freq", 440.0)).mul(control("amp", 0.1))));
 * await d.send(s);
 *
 * const amp = Bus.control(1, { server: s });   // one float the voices follow
 * const g = new Group({ server: s });
 * for (const freq of [220.0, 277.0, 330.0]) {
 *     const n = new Synth("voice", { freq }, { target: g, server: s });
 *     n.map("amp", amp);                         // that control now tracks the bus
 * }
 *
 * amp.set(0.3);                                  // one write, three voices
 * console.log(await amp.get());                  // read back (f32: 0.30000001...)
 *
 * g.free();
 * amp.free();                                    // the slot returns to the pool
 * ```
 */
export class Bus {
    /**
     * The first slot of the run. This is the number that goes on the wire and
     * into a def's `bus` control -- nodes are aimed at it.
     */
    readonly index: number;
    /** How many contiguous slots the run covers. */
    readonly channels: number;
    /** `"audio"` or `"control"`. */
    readonly rate: BusRate;
    /**
     * The server this bus was allocated on (set by `Bus.audio` / `Bus.control`),
     * so its commands know where to go without being told.
     */
    readonly server?: Server;

    constructor(index: number, channels = 1, rate: BusRate = "audio", server?: Server) {
        this.index = index;
        this.channels = channels;
        this.rate = rate;
        this.server = server;
    }

    /**
     * A run of `channels` contiguous audio buses from the server's pool,
     * above the hardware outputs. The server is the ambient session's unless
     * named.
     */
    static audio(channels = 1, { server }: { server?: Server } = {}): Bus {
        const srv = resolveServer(server);
        return srv.audioBuses.alloc(channels, srv);
    }

    /** A run of `channels` contiguous control buses from the server's pool. */
    static control(channels = 1, { server }: { server?: Server } = {}): Bus {
        const srv = resolveServer(server);
        return srv.controlBuses.alloc(channels, srv);
    }

    /**
     * This bus's server, or the ambient one -- a handle built from a reported
     * index carries none.
     */
    private srv(): Server {
        return resolveServer(this.server);
    }

    /** Sets this control bus's value (`/bus_set`). */
    set(value: number): void {
        this.srv().sendMsg("/bus_set", ["i", this.index], ["f", value]);
    }

    /** Reads this control bus's value (`/bus_get`). */
    async get(timeout?: number): Promise<number> {
        const msg = await this.srv().request("/bus_get", [["i", this.index]], {
            expect: ["/bus_get.reply"],
            timeout,
        });
        return Number(msg.args.at(-1));
    }

    /**
     * Asks the server to make this audio bus readable (`/bus_tap`): from the next
     * block on, the engine records it into the shared segment, where a GUI
     * host reads it with zero messages and this client streams it with
     * `Server.streamTaps`. `flag = false` stops.
     *
     * **The bus is the only number you name.** Which of the server's finite
     * sample rings carries it is the server's own bookkeeping, published in
     * the segment for whoever reads the samples. Watches count, so two views
     * of one bus share a ring and the last one to stop frees it. No ack, like
     * `/node_map` (failures reply `/fail` -- an unknown bus, no tap region, or
     * every ring already taken); sequence with `sync` when it matters.
     */
    watch(flag = true): void {
        this.srv().sendMsg("/bus_tap", ["i", Math.trunc(this.index)], ["i", flag ? 1 : 0]);
    }

    /** Returns this bus's run to the server's pool. */
    free(): void {
        const server = this.srv();
        if (this.rate === "audio") server.audioBuses.free(this);
        else server.controlBuses.free(this);
    }
}

/** Anything a command can address by bus index: a handle or the bare number. */
export type BusLike = Bus | number;

/** The index behind a bus handle or a bare number. */
export function busIndex(bus: BusLike): number {
    return typeof bus === "number" ? bus : bus.index;
}

class Allocator {
    readonly rate: BusRate;
    private readonly spaces: IdSpaces;
    private readonly space: "audio" | "control";

    constructor(rate: BusRate, spaces: IdSpaces) {
        requireCore("a bus allocator");
        this.rate = rate;
        this.spaces = spaces;
        this.space = rate === "audio" ? "audio" : "control";
    }

    /**
     * A run of `channels` contiguous buses. Throws when no such run is free
     * -- exhaustion is an explicit failure, never an aliased index.
     */
    alloc(channels = 1, server?: Server): Bus {
        let index: number;
        try {
            index = this.spaces.alloc(this.space, channels);
        } catch {
            throw new AllocationError(`out of ${this.rate} buses`);
        }
        return new Bus(index, channels, this.rate, server);
    }

    /**
     * Returns the bus's run to the pool. A double free (or a bus this
     * allocator never handed out) throws -- losing track of a bus is a client
     * bug, never absorbed silently.
     */
    free(bus: Bus): void {
        try {
            this.spaces.release(this.space, bus.index, bus.channels);
        } catch {
            throw new AllocationError(
                `double free of ${this.rate} bus ${bus.index} ` +
                    `(channels=${bus.channels}): not currently allocated here`,
            );
        }
    }

    /** How many buses are currently allocated. */
    get inUse(): number {
        return this.spaces.inUse(this.space);
    }
}

/**
 * The audio-bus space of a client's {@link IdSpaces}: above the server's own
 * outputs and below the GraphDef private range -- the core's shape.
 */
export class AudioBusAllocator extends Allocator {
    constructor(spaces: IdSpaces) {
        super("audio", spaces);
    }
}

/** The control-bus space of a client's {@link IdSpaces}: below the GraphDef private range. */
export class ControlBusAllocator extends Allocator {
    constructor(spaces: IdSpaces) {
        super("control", spaces);
    }
}

/**
 * The event-bus space of a client's {@link IdSpaces}: below the half the
 * server's MIDI bindings take.
 *
 * An event bus carries notes, not samples, so what this hands out is its
 * number -- a node's `notes` control, `Server.midiBind`'s routing and
 * `Server.busEvent`'s target all take it as a number.
 */
export class EventBusAllocator {
    private readonly spaces: IdSpaces;

    constructor(spaces: IdSpaces) {
        requireCore("an event-bus allocator");
        this.spaces = spaces;
    }

    /**
     * A free event bus. Throws when none is left -- exhaustion is an explicit
     * failure, never an aliased index.
     */
    alloc(): number {
        try {
            return this.spaces.alloc("events", 1);
        } catch {
            throw new AllocationError(
                "out of event buses: free one, or boot the server with more (--event-buses)",
            );
        }
    }

    /** Returns the bus to the pool. A double free throws. */
    free(bus: number): void {
        try {
            this.spaces.release("events", Math.trunc(bus), 1);
        } catch {
            throw new AllocationError(`double free of event bus ${bus}: not currently allocated here`);
        }
    }

    /** How many event buses are currently allocated. */
    get inUse(): number {
        return this.spaces.inUse("events");
    }
}
