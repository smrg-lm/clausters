// The free-standing `play` -- one verb for everything playable (mirrors
// `clausters/play.py`).
//
// `play` is the interactive front door: it plays whatever you hand it against
// the ambient context, so you never spell out a server or a clock for a quick
// take. Like SuperCollider's `play` (and the Python client's), it dispatches
// by kind:
//
// - an `Event` -- or a plain **object** of event keys -- -> a note (immediate
//   outside a clock, timetagged inside one);
// - an `EventPattern` (a `pbind`) -> an `EventStreamPlayer` on a clock;
// - a `Routine`/`Stream`, or a bare **generator** (object or function) ->
//   scheduled on a clock;
// - a **def** (`SynthDef` / `FaustDef` / `GraphDef`) -> sent and instanced on
//   the server. Answers a promise of the node handle -- it plays until you
//   free it -- since the node is made once the server has the def: at once in
//   an offline score, after the def's `/done` on a live server, where a Faust
//   def compiles on a thread of its own;
// - a bare **expression** (a UGen graph, a `ChannelList`, a Faust `Signal`) ->
//   the same, through the ephemeral-def coercion (`defs/asdef.ts`), so
//   `await play(sine(440).mul(0.5))` sounds a def it wrapped for you;
// - a `Timeline` -> played on its own clock (`Timeline.play`), on the ambient
//   server;
// - an `EventSequence` -> loaded as an event lane on a transport of its own
//   and played there, its pass ending where its contents do; a promise of
//   that `Transport`, whose verbs speak the sequence's beats and whose `free`
//   gives the transport back. With no server anywhere, the default session
//   boots one;
//   (`await auto.prepare(server)` first -- see below);
// - a `Buffer` -> sounded through the stock playbuf instrument (a buffer
//   sounds through an instrument; here the verb provides the default one --
//   `rate`/`amp` controls, freed when the take ends), a promise of its node as
//   for a def;
// - anything else following the **timeline-item protocol**
//   (`play(destination)` -- an `OscItem`, ...) -> dispatched to it with the
//   ambient server.
//
// Everything resolves against the ambient environment (the running session,
// else the default one): the server defaults to the ambient session's and the
// clock to the running routine's or, outside one, the default session's clock,
// created and started on first use.
//
// ```ts
// const s = (await Session.embed()).activate();
// play(new Event({ degree: 0 }));                          // one note, now
// play(pbind({ degree: pseq([0, 2, 4]), dur: 0.5 })); // a phrase
// ```

import { main } from "./base/main.ts";
import { Routine, Stream } from "./base/stream.ts";
import type { TempoClock } from "./base/clock.ts";
import { asDef, isExpr } from "./defs/asdef.ts";
import type { Expr } from "./defs/asdef.ts";
import { Buffer } from "./defs/buffer.ts";
import { FaustDef } from "./defs/faustdef.ts";
import { GraphDef } from "./defs/graphdef.ts";
import { Group, Synth } from "./defs/node.ts";
import type { Controls, Node } from "./defs/node.ts";
import type { Server } from "./defs/server/index.ts";
import { SynthDef } from "./defs/synthdef.ts";
import { bufSampleRate, control, out, playBuf, sampleRate } from "./defs/ugens/index.ts";
import { Event } from "./seq/event.ts";
import type { EventDestination } from "./seq/event.ts";
import type { EventStreamPlayer } from "./seq/eventstream.ts";
import { EventPattern, Pattern } from "./seq/pattern.ts";
import { Timeline } from "./seq/timeline.ts";
import { EventSequence } from "./seq/sequence.ts";
import type { PlayDestination } from "./seq/timeline.ts";
import type { Transport } from "./defs/server/transport.ts";

/** Anything `play` knows how to start. */
export type Playable =
    | Event
    | Record<string, unknown>
    | Pattern<unknown>
    | Stream
    | Generator<number | undefined, unknown, unknown>
    | (() => Generator<number | undefined, unknown, unknown>)
    | SynthDef
    | FaustDef
    | GraphDef
    | Expr
    | Timeline
    | EventSequence
    | Buffer
    | { play(destination: unknown): unknown };

export interface PlayOptions {
    /** The destination server; the ambient one by default. */
    server?: Server;
    /**
     * The clock to schedule on (patterns and routines); the running routine's
     * by default, else the default session's, started on first use. Ignored by
     * a bare event played immediately, by a def or a buffer, and by a timeline,
     * which plays on a clock of its own.
     */
    clock?: TempoClock;
    /**
     * Start quantization for a pattern, routine or timeline (a timeline starts
     * on the ambient clock's grid).
     */
    quant?: number;
    /**
     * The controls (ports, for a `GraphDef`) a def is instanced with; for a
     * `Buffer`, the stock instrument's `rate` (a musical ratio) and `amp`.
     */
    controls?: Controls;
}

/**
 * Plays `playable` against the ambient context.
 *
 * Returns something that knows how to end what just started: the completed
 * event for an event or object (`free()` / `release()`), the
 * `EventStreamPlayer` for a pattern (`stop()`), the routine for a routine, the
 * node handle for a def or a buffer (`free()`), as a promise kept once the
 * server has the def, the timeline itself (`stop()`), and for a sequence a
 * promise of the `Transport` it plays on (`stop()`, `wait()`).
 */
export function play(playable: EventPattern, options?: PlayOptions): EventStreamPlayer;
export function play(playable: Pattern<unknown>, options?: PlayOptions): never;
export function play(
    playable: Stream | Generator<number | undefined, unknown, unknown>
        | (() => Generator<number | undefined, unknown, unknown>),
    options?: PlayOptions,
): Stream;
export function play(playable: SynthDef | FaustDef | GraphDef | Expr, options?: PlayOptions): Promise<Node>;
export function play(playable: EventSequence, options?: PlayOptions): Promise<Transport>;
export function play(playable: Timeline, options?: PlayOptions): Timeline;
export function play(playable: Buffer, options?: PlayOptions): Promise<Synth>;
export function play<R>(
    playable: { play(destination: unknown): R },
    options?: PlayOptions,
): R;
export function play(playable: Event | Record<string, unknown>, options?: PlayOptions): Event;
export function play(playable: Playable, options?: PlayOptions): unknown;
export function play(playable: Playable, options: PlayOptions = {}): unknown {
    const { server, clock, quant, controls } = options;

    if (playable instanceof Event) {
        return playable.play(destinationFor(server));
    }
    if (playable instanceof Stream) {
        return playable.play(main.playClock(clock), quant);
    }
    if (playable instanceof EventPattern) {
        return playable.play(clock, destinationFor(server), quant) as EventStreamPlayer;
    }
    if (playable instanceof Pattern) {
        throw new TypeError(
            `${playable} is a pattern of values and does not play: a pattern is the definition `
            + "of a generator, and it plays when its values are events (a pbind, or a "
            + "pseq/prand/pn over event patterns only). render() generates a value pattern's values",
        );
    }
    if (isGenerator(playable) || isGeneratorFunction(playable)) {
        return asRoutine(playable).play(main.playClock(clock), quant);
    }
    if (
        playable instanceof SynthDef
        || playable instanceof FaustDef
        || playable instanceof GraphDef
    ) {
        return playDef(playable, main.resolveServer(server), controls);
    }
    if (isExpr(playable)) {
        // A bare expression: coerced into an ephemeral def and played like
        // any other. The def is named `tmp_*`, so the server never persists
        // it, and it is this call's alone.
        return playDef(asDef(playable), main.resolveServer(server), controls);
    }
    if (playable instanceof EventSequence) {
        return playable.play({ server });
    }
    if (playable instanceof Timeline) {
        return playable.play({
            at: 0,
            quant,
            destination: main.resolveServer(server) as unknown as PlayDestination,
        });
    }
    if (playable instanceof Buffer) {
        return playBuffer(playable, main.resolveServer(server), controls);
    }
    if (typeof playable === "object" && typeof (playable as Playable & {
        play?: unknown;
    }).play === "function") {
        // The timeline-item protocol (`OscItem`, and anything else a
        // timeline could hold): play(destination).
        return (playable as { play(destination: unknown): unknown })
            .play(main.resolveServer(server));
    }
    if (typeof playable === "object" && playable !== null) {
        return new Event(playable as Record<string, unknown>).play(destinationFor(server));
    }
    throw new TypeError(
        `don't know how to play ${String(playable)}; expected an Event or event ` +
            "object, an EventPattern (pbind), a Routine/Stream or generator, a " +
            "def (SynthDef/FaustDef/GraphDef) or a bare expression, a Timeline, an " +
            "EventSequence, a " +
            "Buffer, or anything with play(destination)",
    );
}

/** The ambient server as an event destination. */
function destinationFor(server?: Server): EventDestination {
    return main.resolveServer(server) as unknown as EventDestination;
}

function isGenerator(value: unknown): value is Generator<number | undefined, unknown, unknown> {
    return (
        typeof value === "object" && value !== null
        && typeof (value as { next?: unknown }).next === "function"
        && typeof (value as { [Symbol.iterator]?: unknown })[Symbol.iterator] === "function"
    );
}

function isGeneratorFunction(value: unknown): boolean {
    return typeof value === "function"
        && value.constructor?.name === "GeneratorFunction";
}

/**
 * A `Routine` over a generator: a generator *function* is wrapped directly; an
 * already-created generator object is played through once (a `reset` cannot
 * restart it -- pass the function to keep it re-runnable).
 */
function asRoutine(playable: unknown): Routine {
    if (isGeneratorFunction(playable)) {
        return new Routine(playable as () => Generator<number | undefined, unknown, unknown>);
    }
    return new Routine(() => playable as Generator<number | undefined, unknown, unknown>);
}

/**
 * Sends `def` (any family) and instances it: `/graph_new` for a `GraphDef`,
 * `/synth_new` otherwise. Answers the node handle.
 *
 * The node is made once the server has the def, as the reference client's
 * `play` does: a live server answers the send with `/done`, and a Faust def
 * compiles on a thread of its own, so a creation sent before that names a def
 * the server does not have yet. Offline nothing answers and the score is
 * ordered, so both go into it at once, before this returns -- which is what
 * keeps a `play` inside a routine at the routine's own time in a render.
 */
async function playDef(
    def: SynthDef | FaustDef | GraphDef,
    server: Server,
    controls?: Controls,
): Promise<Node> {
    const sent = def.send(server, { wait: !server.scoring });
    if (!server.scoring) await sent;
    if (def instanceof GraphDef) {
        return Group.graph(def.name, controls, { server });
    }
    return new Synth(def.name, controls, { server });
}

/**
 * A buffer sounds through an instrument (see `docs/decisions.md`); here the
 * verb provides the stock one -- one `playBuf` lane per channel, with `rate`
 * and `amp` controls -- and frees it when the take ends (the buffer's frames
 * over its rate). Answers the `Synth`, made once the server has the def, as
 * {@link playDef} says.
 */
function playBuffer(buffer: Buffer, server: Server, controls?: Controls): Promise<Synth> {
    // Refused here, before the promise: a length nobody read is the caller's
    // mistake, said where the call is.
    if (!buffer.frames) {
        throw new Error(
            "cannot play a buffer of unknown length; read its shape first "
                + "(await buffer.info())",
        );
    }
    return soundBuffer(buffer, server, controls);
}

async function soundBuffer(buffer: Buffer, server: Server, controls?: Controls): Promise<Synth> {
    const channels = Math.max(1, buffer.channels);
    const buf = control("buf", 0.0);
    // `rate` is a musical ratio: the def rescales it by the buffer's own
    // sample rate, so a take plays at pitch on any engine rate.
    const rate = control("rate", 1.0).mul(bufSampleRate(buf)).div(sampleRate());
    const amp = control("amp", 1.0);
    const def = new SynthDef(
        `_playbuf${channels}`,
        ...Array.from({ length: channels }, (_, ch) =>
            out(ch, playBuf(buf, ch, rate).mul(amp))),
    );
    const sent = def.send(server, { wait: !server.scoring });
    if (!server.scoring) await sent;
    const given = controls ? Object.fromEntries(Object.entries(controls)) : {};
    const node = new Synth(def.name, { buf: buffer.bufnum, ...given }, { server });
    const fileRate = buffer.sampleRate || 48_000.0;
    const speed = Number((given as Record<string, number>).rate ?? 1.0);
    server.sendBundleAfter(buffer.frames / fileRate / speed, [
        ["/node_free", ["i", node.id]],
    ]);
    return node;
}
