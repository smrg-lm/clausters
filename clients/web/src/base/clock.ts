// The TempoClock: musical time, and the driver that resumes routines on it
// (mirrors `clausters/base/clock.py`).
//
// The seam between the shared core and the host language. The clock owns the
// scheduling queue and the beat/second arithmetic -- both of them
// `clausters-core`'s, reached through the wasm door, so timing matches the
// server's own sample clock. The queue holds **routines** (and one-shot
// callables); resuming a routine (the `yield` driver) stays in TypeScript.
//
// The defining property is that the **logical beat advances only by the
// routines' yields**, never by wall-clock drift: a routine that yields `0.25`
// is resumed exactly a quarter-beat later, whatever the browser's timers do.
// That is what makes inter-event timing exact -- and, with a `SampleClockTimebase`,
// sample-accurate. The wake-up only has to arrive within the emission
// headroom (`Server.latency`); the exactness rides on the timetag, not on the
// wake-up.
//
// The clock does **not** talk to the server. It only schedules and reports
// time (`beats`, `beats2secs`, `startTime`); emitting belongs to `Server`,
// which reads the clock of the routine it is resuming. Anchoring to a
// server's sample clock is likewise the Server's job -- `server.sampleTimebase()`
// hands back a timebase this clock merely reads, and `joinTransport` reads a
// server's shared grid **once**, at the join, keeping three numbers: after it
// the clock is as offline as before.

import { Scheduler } from "../core/clausters_core_web.js";
import { currentRoutine } from "./context.ts";
import { TempoMap, tempoEnv } from "./time.ts";
import type { CurveSpec, TempoEnvelope, TimeUnit } from "./time.ts";
import { Stream, resume } from "./stream.ts";
import {
    MonotonicTimebase,
    SampleClockTimebase,
    bar,
    beatInBar,
    quantDelay,
    samplesToSecs,
} from "./timebase.ts";
import { main } from "./main.ts";
import type { SessionLike } from "./main.ts";
import type { Server } from "../defs/server/index.ts";
import { LogicalTimebase } from "./timebase.ts";
import type { Timebase } from "./timebase.ts";
import type { TickReply, TickRequest } from "./tick-worker.ts";

/**
 * Anything the clock can resume: a stream (a `Routine`), or a plain callable
 * for a one-shot. A callable that returns a number is rescheduled by that
 * many beats; one returning nothing runs once.
 */
export type Schedulable = Stream | (() => number | void);

// ---- the pacing seam ----

/**
 * How the clock is woken. One wake is pending at a time: scheduling again
 * replaces it, which is all a single-queue driver needs.
 */
export interface Ticker {
    /** Wakes `callback` in `seconds`, replacing any pending wake. */
    schedule(seconds: number, callback: () => void): void;
    /** Drops the pending wake, if any. */
    cancel(): void;
    /** Releases whatever the ticker holds. */
    close(): void;
}

/**
 * The page-thread ticker. Correct everywhere, but clamped when nested and
 * throttled to about a second in a background tab -- which is why the browser
 * default is the worker one.
 */
export function timerTicker(): Ticker {
    let pending: ReturnType<typeof setTimeout> | null = null;
    const cancel = () => {
        if (pending !== null) clearTimeout(pending);
        pending = null;
    };
    return {
        schedule(seconds, callback) {
            cancel();
            pending = setTimeout(callback, Math.max(seconds, 0) * 1000);
        },
        cancel,
        close: cancel,
    };
}

/**
 * A ticker driven by hand: what tests wake with, so the same driver the
 * browser runs advances deterministically and instantly.
 */
export interface ManualTicker extends Ticker {
    /** The seconds the clock last asked to sleep, or `null` when it is idle. */
    readonly pending: number | null;
    /** Runs the pending wake. */
    fire(): void;
}

export function manualTicker(): ManualTicker {
    let seconds: number | null = null;
    let callback: (() => void) | null = null;
    return {
        get pending() {
            return seconds;
        },
        schedule(s, cb) {
            seconds = s;
            callback = cb;
        },
        cancel() {
            seconds = null;
            callback = null;
        },
        close() {
            this.cancel();
        },
        fire() {
            const run = callback;
            seconds = null;
            callback = null;
            run?.();
        },
    };
}

/**
 * The page's one tick worker, shared by every clock on it (a worker per clock
 * would give nothing: the work is a `setTimeout`).
 */
let sharedWorker: Worker | null = null;
/** Whether the worker has said it runs ({@link workerTicker}). */
let workerReady = false;
let nextTickerId = 1;
let nextWake = 1;
/** The armed wake of each ticker, by id: the one a reply must name to run. */
const tickCallbacks = new Map<number, { wake: number; run: () => void }>();

function tickWorker(): Worker {
    if (sharedWorker === null) {
        sharedWorker = new Worker(new URL("./tick-worker.js", import.meta.url), {
            type: "module",
        });
        sharedWorker.onmessage = (event: MessageEvent<TickReply>) => {
            if ("ready" in event.data) {
                workerReady = true;
                return;
            }
            const { id, wake } = event.data;
            const armed = tickCallbacks.get(id);
            if (armed?.wake !== wake) return; // a wake replaced, or run already
            tickCallbacks.delete(id);
            armed.run();
        };
    }
    return sharedWorker;
}

/**
 * The browser ticker: the wake-up is timed in a worker, so a background tab's
 * timer throttling cannot starve the schedule.
 *
 * **Until the worker runs**, a wake is also armed on the page's own timer,
 * and whichever comes first runs it: a worker's script loads before it reads
 * its first message, and on a cold start that can take longer than a clock's
 * first wait -- the first notes of a pattern played as the clock is made
 * came late by however long it took. Each wake is numbered, so the other
 * timer's answer, or a stale one, runs nothing.
 */
export function workerTicker(): Ticker {
    const worker = tickWorker();
    const id = nextTickerId++;
    const post = (msg: TickRequest) => worker.postMessage(msg);
    let fallback: ReturnType<typeof setTimeout> | null = null;
    const dropFallback = () => {
        if (fallback !== null) clearTimeout(fallback);
        fallback = null;
    };
    return {
        schedule(seconds, callback) {
            dropFallback();
            const wake = nextWake++;
            const ms = Math.max(seconds, 0) * 1000;
            tickCallbacks.set(id, { wake, run: callback });
            // An instant, not a delay: see `TickRequest`.
            post({ id, wake, at: performance.timeOrigin + performance.now() + ms });
            if (!workerReady) {
                fallback = setTimeout(() => {
                    fallback = null;
                    if (tickCallbacks.get(id)?.wake !== wake) return;
                    tickCallbacks.delete(id);
                    callback();
                }, ms);
            }
        },
        cancel() {
            dropFallback();
            tickCallbacks.delete(id);
            post({ id, cancel: true });
        },
        close() {
            this.cancel();
        },
    };
}

/**
 * The default ticker for this environment: the worker where there is one, the
 * page timer otherwise (node, and any environment without `Worker`).
 */
export function defaultTicker(): Ticker {
    return typeof Worker === "undefined" ? timerTicker() : workerTicker();
}

// ---- the clock ----

/**
 * One queued item and how many times it is currently queued (the same
 * routine may sit in the queue more than once).
 */
interface Entry {
    item: Schedulable;
    queued: number;
}

export interface TempoClockOptions {
    /**
     * The physical time this clock reads and waits against, and **fixed for
     * the clock's life** -- a clock never changes mode. Omitted, it is the
     * active session's (an embedded or live session is on the server's sample
     * clock, an offline one on its `LogicalTimebase`), and with no session
     * active the page's monotonic clock. A clock made while a session is
     * active is kept in that session, and a timebase other than the session's
     * throws. A clock on a server's samples is made with
     * `Server.sampleTimebase()`.
     */
    timebase?: Timebase;
    /** How the clock is woken. Defaults to `defaultTicker()`. */
    ticker?: Ticker;
    /**
     * A map to **read** instead of building one. Every clock builds its own,
     * so nothing has to be passed for the ordinary case; this is how two
     * clocks come to be reading one map.
     */
    tempoMap?: TempoMap;
    /**
     * A label. Says *what* this clock is (`"lead"`, `"canon 3"`), never which
     * one it is -- the same rule a document node's name follows. It is what a
     * saved clock is recognised by when an multitrack is written against it.
     */
    name?: string;
}

/** What {@link TempoClock.setTempo} takes beside the tempo. */
export interface SetTempoOptions {
    /** How far the change is spread; omitted, the change is a step. */
    over?: number;
    /** What `over` (or an envelope's times) measures. */
    unit?: TimeUnit;
    /** The shape of the change. An envelope carries its own. */
    curve?: CurveSpec;
    /**
     * The beat to write at. Omitted, the gesture is written *here* -- which is
     * not quite the same as `beats()`; see {@link TempoClock.setTempo}.
     */
    at?: number;
}

/**
 * Every clock alive in the process, so that a panic reaches the ones nobody
 * kept: a clock made with no session ambient belongs to the default session,
 * which holds no list of them (see `Environment.panic`). Weakly: a clock
 * nobody holds any more is not kept alive by this.
 */
const ALIVE = new Set<WeakRef<TempoClock>>();
const forgetClock = new FinalizationRegistry<WeakRef<TempoClock>>((ref) => ALIVE.delete(ref));

/** The clocks alive now -- the panic's list. */
export function aliveClocks(): TempoClock[] {
    const clocks: TempoClock[] = [];
    for (const ref of ALIVE) {
        const clock = ref.deref();
        if (clock !== undefined) clocks.push(clock);
    }
    return clocks;
}

/** A scheduler that keeps musical time in beats and resumes routines on it. */
export class TempoClock {
    /**
     * The beat->second map, and the clock's whole relation to time. It
     * starts as one constant-tempo segment, which computes exactly the affine
     * expression this clock always used; {@link TempoClock.setTempo} records a
     * breakpoint on it instead of overwriting the one anchor there used to be,
     * so what a tempo change moved stays knowable afterwards.
     *
     * It is a pure function of a beat -- it knows nothing of *now* -- which is
     * what lets an editor draw the structure from the same one the clock plays by.
     *
     * Assigning it hands the clock a tempo written elsewhere -- a timeline's
     * map, a multitrack's -- and the map is **adopted, not copied**: a second
     * clock assigned the same map is reading the same map, and a gesture
     * written on either is written on both. Pass `m.copy()` to fork instead.
     *
     * Do it before `start` -- replacing the map under a running clock moves
     * every beat that has not fired yet, which is a seek and not a tempo
     * change.
     *
     * **What a shared map costs, and it is one thing.** The driver recomputes
     * every wait from the map on each pass, so an edit made anywhere is *read*
     * correctly with nothing to invalidate. What a clock cannot see is an edit
     * made through another holder while it sleeps: it wakes on the wait it had
     * already computed, and only then reads the new map. Its own gesture
     * ({@link TempoClock.setTempo}) wakes it at once; for an edit written
     * from elsewhere, call {@link TempoClock.resync} on the clocks
     * reading it -- or compare `map.version`, which is what it is there for.
     */
    get map(): TempoMap {
        return this.tempoMapHeld;
    }

    set map(tempoMap: TempoMap) {
        this.tempoMapHeld = tempoMap;
        this.wakeSoon();
    }

    /**
     * The clock as JSON: its name and its tempo map.
     *
     * **Only these two are worth keeping.** Its position is transport, its
     * queue is what happens to be scheduled, and its timebase is a choice of
     * the *run* -- whether it paces against the page's clock or a server's
     * sample counter says nothing about the tempo. `load` reads it back.
     *
     * A structure that holds a tempo saves its own map rather than a clock: a
     * `Timeline` its `map`, a `Multitrack` its tempo entries.
     */
    dump(): string {
        return JSON.stringify({
            name: this.name,
            map: JSON.parse(this.tempoMapHeld.dump()) as unknown,
        });
    }

    /**
     * A clock rebuilt from what {@link TempoClock.dump} wrote: the same name,
     * the same tempo map, and a timebase that is this run's rather than the
     * saved one's (there is no saved one -- see `dump`). `undefined` on
     * anything this client could not have written.
     */
    static load(json: string, options: TempoClockOptions = {}): TempoClock | undefined {
        let name: unknown;
        let points: unknown;
        try {
            ({ name, map: points } = JSON.parse(json) as { name: unknown; map: unknown });
        } catch {
            return undefined;
        }
        if (name !== null && typeof name !== "string") return undefined;
        const map = TempoMap.load(JSON.stringify(points));
        if (map === undefined) return undefined;
        return new TempoClock(1.0, { ...options, tempoMap: map, name: name ?? undefined });
    }

    /**
     * Wake the driver so it re-reads the map -- after an edit written through
     * another holder of a **shared** map.
     *
     * A clock's own gesture ({@link TempoClock.setTempo}) does this for you.
     * This is the call for the other direction: a document's map edited by an
     * editor, or by a second clock, and this one still asleep on a wait
     * computed before the edit.
     */
    resync(): this {
        this.wakeSoon();
        return this;
    }

    /** What this clock is called, or `null`. A label, not an identity. */
    name: string | null;

    private tempoMapHeld: TempoMap;
    private readonly timebaseHeld: Timebase;

    /**
     * The physical time this clock paces against, fixed when the clock is
     * made: the page's monotonic clock, a server's sample clock, or an offline
     * run's logical time. `Server` reads it to choose how to stamp what it
     * emits. Read-only: a clock that changed mode would have its queued beats
     * measured against two times.
     */
    get timebase(): Timebase {
        return this.timebaseHeld;
    }
    /**
     * The environment this clock belongs to.
     *
     * **A clock built while a session is ambient adopts it**, and the session
     * keeps it and closes it. That is not a convenience: it is the
     * back-reference ambient resolution follows, and a play running on this
     * clock resolves *that* session's server and random root -- which is what
     * keeps several sessions on one page isolated from each other. A clock
     * built with no session ambient has `null` here and resolves against the
     * default session.
     *
     * The clock still never talks to a server -- this is a field it is read
     * through, not a collaborator it calls.
     */
    session: SessionLike | null = null;

    /** The joined `/transport_set` grid, or `null` on this clock's own beats. */
    private transport: { kind: "sample" | "wall"; origin: number; tempo: number } | null = null;
    private readonly queue = new Scheduler();
    private readonly items = new Map<number, Entry>();
    private readonly ids = new WeakMap<object, number>();
    private nextId = 1;
    private readonly ticker: Ticker;
    private running = false;
    private mode: "rt" | "nrt" | "stopped" = "stopped";
    /** The yield-driven beat while an item is being resumed. */
    private logicalBeat = 0;
    private monoStart: number | null = null;
    private unixStart: number | null = null;
    /** The timebase instant `freeze` held the beat at, or `null` when running. */
    private frozenAt: number | null = null;
    private pumping = false;
    /**
     * On a `LogicalTimebase`, whether `stop` has halted the clock: a render
     * drives a clock that is started and not halted.
     */
    private halted = false;
    /** Whether a play onto this clock, stopped, has been said once. */
    private saidStopped = false;
    /**
     * The beat a `locate` made from inside this clock's own wake moved to, so
     * the waking routine is requeued from there (see `wake`).
     */
    private located: number | null = null;

    constructor(tempo = 1.0, { timebase, ticker, tempoMap, name }: TempoClockOptions = {}) {
        this.name = name ?? null;
        this.tempoMapHeld = tempoMap ?? new TempoMap(tempo);
        const ambient = main.ambientSession();
        const resolved = ambient?.timebaseForClock?.(timebase) ?? timebase;
        this.timebaseHeld = resolved ?? new MonotonicTimebase();
        this.ticker = ticker ?? defaultTicker();
        if (this.timebaseHeld instanceof LogicalTimebase) this.timebaseHeld.join(this);
        ambient?.adopt?.(this);
        const ref = new WeakRef(this);
        ALIVE.add(ref);
        forgetClock.register(this, ref);
    }

    // ---- beat/second math (through the core) ----

    /**
     * Beats per second **at the beat the clock is on** -- the tempo that is
     * sounding, read from the map (`map.tempoAt(beats())`). Inside a routine
     * this clock is waking, that beat is the routine's logical one (`beats`).
     *
     * Under a constant tempo, and after a ramp has finished, this is the last
     * change's tempo. *Inside* a ramp it is the tempo reached so far, not the
     * one being ramped to: the destination is `map.last()`, and a map whose
     * map has changes still ahead of the playhead has not reached them.
     *
     * It is a reading, and assigning it throws a `TypeError`: a tempo change
     * is written at a place on the map, and {@link TempoClock.setTempo} is the
     * verb that says where (the beat the clock is on, unless `at` says
     * otherwise).
     */
    get tempo(): number {
        return this.tempoMapHeld.tempoAt(this.beats());
    }

    set tempo(tempo: number) {
        throw new TypeError(
            "TempoClock.tempo is read-only: it is the tempo sounding at the beat "
            + `the clock is on. Change it with clock.setTempo(${tempo})`,
        );
    }

    /**
     * A beat position in seconds, through the structure's time map. Under one tempo
     * this is the affine conversion it has always been; across a tempo change it
     * is the integral, so a beat before the change still reports the second it
     * actually fell on.
     */
    beats2secs(beats: number): number {
        return this.tempoMapHeld.secsAt(beats);
    }

    /** Seconds as a beat position -- the inverse of {@link TempoClock.beats2secs}. */
    secs2beats(secs: number): number {
        return this.tempoMapHeld.beatsAt(secs);
    }

    /**
     * `now`, on this clock's timebase -- or, from inside a routine this clock
     * is waking, the instant that wake is for.
     */
    private wokenFor(now: number): number {
        const routine = currentRoutine();
        if (routine !== null && routine.clock === this && this.monoStart !== null) {
            return this.monoStart + this.beats2secs(routine.logicalBeat);
        }
        return now;
    }

    /**
     * The clock's current beat.
     *
     * **Inside a routine this clock is waking, the routine's logical beat**:
     * the yield-exact instant the wake is for, which everything it emits is
     * stamped at and {@link TempoClock.setTempo} writes at -- not wherever
     * physical time has got to by the time the code reads it. That is sclang's
     * rule, and it is what makes a routine read the same numbers live and
     * offline.
     *
     * Anywhere else, the paced elapsed beat while running (what scheduling
     * relative to "now" reads), else the yield-driven logical beat -- before the
     * first `start`, and after a `stop`, which holds the beat it reached.
     */
    beats(): number {
        const routine = currentRoutine();
        if (routine !== null && routine.clock === this) return routine.logicalBeat;
        const timebase = this.timebase;
        if (timebase instanceof LogicalTimebase) {
            // Offline: the exact beat while this clock is being woken, the held
            // beat while it is not placed or halted, and otherwise the run's
            // current second read through the map.
            if (timebase.waking === this || this.halted || this.monoStart === null) {
                return this.logicalBeat;
            }
            if (this.frozenAt !== null) return this.secs2beats(this.frozenAt - this.monoStart);
            return this.secs2beats(timebase.now() - this.monoStart);
        }
        if (!this.running || this.monoStart === null) return this.logicalBeat;
        if (this.frozenAt !== null) {
            return this.secs2beats(this.frozenAt - this.monoStart);
        }
        return this.secs2beats(this.timebase.now() - this.monoStart);
    }

    /**
     * Moves the clock's logical beat to `beat` without moving physical time:
     * from here, `beat` falls on the physical now.
     *
     * A stopped clock holds `beat` and the next `start` resumes there. A
     * running one places its origins so that `beat` is now, and the rest
     * follows from that rule rather than being prevented:
     *
     * - what is queued keeps its absolute beat, so a locate forward wakes every
     *   item due before `beat` at once, late, and a locate back makes each wait
     *   the difference;
     * - bundles already sent inside the server's latency sound where they were
     *   -- nothing recalls them;
     * - the tempo map does not change: a locate back before a tempo change
     *   replays it, a locate forward enters the tempo there;
     * - `quant` on the clock's own grid follows the new beat (a joined grid is
     *   the server's and does not), and timetags follow the origins;
     * - a frozen clock stays frozen, at `beat`;
     * - from inside a routine on this clock, that routine's beat jumps and its
     *   next `yield` counts from `beat` -- and `beat` falls on the instant the
     *   routine was woken for, not on however late the code got to run: the
     *   rule `beats` answers by there. A loop that locates back to its start on
     *   every pass would otherwise start each pass a wake's lateness after the
     *   last, and drift.
     *
     * Offline it is the same operation on the run's `LogicalTimebase`.
     */
    locate(beat: number): this {
        const secs = this.beats2secs(beat);
        const timebase = this.timebase;
        if (timebase instanceof LogicalTimebase) {
            if (this.monoStart !== null && !this.halted) {
                this.monoStart = (this.frozenAt ?? timebase.now()) - secs;
            }
        } else if (this.running && this.monoStart !== null) {
            const nowTb = timebase.now();
            const at = this.frozenAt ?? this.wokenFor(nowTb);
            this.monoStart = at - secs;
            this.unixStart = Date.now() / 1000 - (nowTb - at) - secs;
        }
        this.logicalBeat = beat;
        const routine = currentRoutine();
        if (routine !== null && routine.clock === this) {
            routine.logicalBeat = beat;
            this.located = beat;
        }
        if (!(timebase instanceof LogicalTimebase)) {
            this.ticker.cancel();
            this.wakeSoon();
        }
        return this;
    }

    // ---- the freeze gate (a server transport's pause, reaching the clock) ----

    /** Whether the beat is held where `freeze` left it. */
    get frozen(): boolean {
        return this.frozenAt !== null;
    }

    /**
     * Holds the logical beat where it is, without stopping the clock.
     *
     * This is how a server transport's pause reaches a client
     * (`Server.transportStop` on a governed group). The timebase only decides
     * how long to sleep between events and how to stamp one, so a page whose
     * server froze would otherwise keep advancing beats and scheduling events
     * ahead -- running away from a transport that is not moving. Freezing stops the
     * beat instead of stopping the playhead: what was already scheduled stays
     * scheduled, and the server's frozen queue holds it.
     *
     * The client's reaction does not have to be precise. Between the server's
     * stop and this call a little look-ahead has already gone out; it lands in
     * the server's frozen queue and fires on resume in its exact relative
     * place. The exactness is the engine's, not the page's.
     *
     * Idempotent: freezing an already frozen clock keeps the first freeze's
     * position.
     */
    freeze(): this {
        if (this.frozenAt === null) {
            this.frozenAt = this.timebase.now();
            if (!(this.timebase instanceof LogicalTimebase)) this.ticker.cancel();
        }
        return this;
    }

    /**
     * Whether the beat advances **by itself**: the real-time driver is running
     * (`start`, not yet `stop`ped).
     *
     * False before the first `start` and during an offline render, whose beat is
     * the queue's position and not the wall's -- the distinction a caller needs
     * before treating `beats()` as a thing that moves while it waits (a
     * transport sweeping a cursor over the last item's tail). Freezing does not
     * change it: a frozen clock is rolling and held.
     */
    get rolling(): boolean {
        return this.running && this.mode === "rt";
    }

    /**
     * Resumes from where `freeze` left the beat.
     *
     * The pacing origin shifts by the time spent frozen, so those seconds are
     * not part of the music: the beat picks up where it stopped rather than
     * jumping forward by the length of the pause. The wall-clock origin shifts
     * with it, so the timetags stamped after the resume are not early by the
     * pause either.
     */
    thaw(): this {
        if (this.frozenAt !== null) {
            const held = this.timebase.now() - this.frozenAt;
            if (this.monoStart !== null) this.monoStart += held;
            if (this.unixStart !== null) this.unixStart += held;
            this.frozenAt = null;
            this.pump();
        }
        return this;
    }

    /**
     * The wall-clock origin (Unix seconds) of the current beat axis -- the
     * instant beat 0 falls on -- or `null` before the first `start`. The
     * Server turns a logical beat into a timetag from it: the **wall** clock,
     * kept apart from the monotonic pacing source so timetags stay valid Unix
     * time. A `stop` leaves it in place (it is the axis a later `start`
     * resumes); a `start` re-places it so the held beat maps to now.
     */
    get startTime(): number | null {
        return this.unixStart;
    }

    /**
     * The timebase value of the current beat axis' zero, placed by `start`.
     * For a sample timebase this is `sampleOrigin / sampleRate`, which the
     * Server turns into the absolute sample for `/sched_at`.
     */
    get pacingOrigin(): number | null {
        return this.monoStart;
    }

    /** How many items are queued. */
    get queued(): number {
        return this.queue.len;
    }

    /**
     * **The tempo gesture**, from the beat the clock is on.
     *
     * With no `over` it is a **step**: the tempo changes from here, pinning the
     * current instant, so the beat the clock is on keeps mapping to the second
     * it already mapped to and nothing already scheduled jumps.
     *
     * With `over` it is a **shape written over a stretch** -- an accelerando or
     * a ritardando reaching `tempo` and holding it. And `tempo` may be an
     * envelope (anything with `levels`, `times` and `curves`), in which case
     * the whole shape is written in one call and `over` is not needed: its own
     * times are the extents.
     *
     * `unit` says what `over` (or an envelope's times) measures -- `"beats"`,
     * or `"seconds"` (`"secs"`). In seconds the width in beats is solved
     * exactly, so an accelerando can be asked for by how long it lasts rather
     * than by how many beats it covers. `curve` is the shape: `"linear"`
     * (`"lin"`), `"exponential"` (`"exp"`) or a numeric curvature (0 is linear, positive starts slow, negative starts
     * fast); an envelope carries its own and this is ignored.
     *
     * A tempo envelope is of **finite duration** -- after its last segment the
     * tempo it reached holds. A sustain or a loop point is refused rather than
     * ignored: those are a gate's ideas, and a document's tempo has no gate.
     *
     * A change is **recorded** rather than overwriting what came before, so the
     * beats before it stay convertible afterwards.
     *
     * **Where "here" is.** With no `at`, a gesture made from inside a routine
     * on this clock is written at the routine's own **logical** beat -- the
     * yield-exact instant every event of that wake already shares -- and
     * anywhere else at `beats()`. The two differ by however far the driver has
     * paced past the wake, which is inaudible and is not nothing: it is what
     * writes a breakpoint at 3.00034 instead of 3, and a map that will be
     * **saved as a document's tempo** carries that forever. Pass `at` to say
     * where explicitly, in beats, which is also how a tempo is written for a
     * document before any clock has run.
     *
     * **Against a map that was written ahead of the clock** -- a document's tempo
     * track, a shared map, anything with breakpoints still in front of the
     * playhead -- the gesture says *from here on*, and what was planned after
     * this beat is dropped. That is what a live change means: the past is
     * untouched and stays convertible, and the future is the one being played
     * now. A rehearsal that must not rewrite the document runs on
     * `clock.map = timeline.map.copy()` -- adopting is authoring, forking is
     * performing.
     */
    setTempo(
        tempo: number | TempoEnvelope,
        { over, unit = "beats", curve = "linear", at: writeAt }: SetTempoOptions = {},
    ): this {
        const at = writeAt ?? this.beats();
        // A gesture is anchored where it is written, so anything the map still
        // holds past that beat is a plan this gesture replaces. The map itself stays
        // append-only -- refusing to go backwards is right for a value; saying
        // "from here on" is the *gesture's* job, and it is the one thing that
        // lets a live change land on a map written ahead of time.
        this.tempoMapHeld.truncateFrom(at);
        if (typeof tempo === "number") {
            if (over === undefined) {
                // A breakpoint, not an overwrite. The map keeps the second `at`
                // already fell on, which is what makes the change free of a
                // discontinuity -- and, unlike the single anchor this used to
                // be, it also keeps every earlier tempo, so the beats before
                // the change stay convertible.
                this.tempoMapHeld.push(at, tempo);
            } else {
                // The tempo the shape departs from is the one sounding at `at`,
                // not the affine cache's, which is the last segment's and would
                // be a shape's destination.
                tempoEnv(this.tempoMapHeld, at,
                         [this.tempoMapHeld.tempoAt(at), tempo], [over], curve, unit);
            }
        } else {
            if (tempo.releaseNode != null || tempo.loopNode != null) {
                throw new Error(
                    "a tempo envelope is of finite duration: it has no gate, so a "
                    + "releaseNode or a loopNode has nothing to mean",
                );
            }
            tempoEnv(this.tempoMapHeld, at, tempo.levels, tempo.times,
                     tempo.curves ?? curve, unit);
        }
        this.wakeSoon();
        return this;
    }

    /**
     * The 0-based bar index the clock's current beat (or an explicit `beats`)
     * falls in, on a grid of `quant` beats per bar.
     */
    bar(quant: number, beats?: number): number {
        return bar(beats ?? this.beats(), quant);
    }

    /** The beat within its bar, in `[0, quant)`. */
    beatInBar(quant: number, beats?: number): number {
        return beatInBar(beats ?? this.beats(), quant);
    }

    // ---- the shared transport (phase alignment) ----

    /**
     * Adopts a master `server`'s shared `/transport_set` beat grid as this
     * clock's tempo and grid, so a `quant`-ed routine starts on the **same**
     * beat as every other client joined to it -- a page opened halfway through
     * a bar still lands on the next bar line the conductor and every other
     * client land on.
     *
     * Reads the transport once; a server with none defined leaves the clock on
     * its own grid (no-op). A clock on a `SampleClockTimebase`
     * aligns **sample-exactly**, since the grid is defined on the very counter
     * it paces against; a wall-clock one aligns to beats through the server's
     * `/clock_query` anchor (drift-bounded, and re-joining re-anchors it).
     *
     * The rule the clock never bends holds here too: it does not *talk* to a
     * server -- this reads the grid once, off a handle you pass, and keeps
     * three numbers. Nothing about a joined clock is asynchronous afterwards.
     */
    async joinTransport(server: Server, timeout?: number): Promise<this> {
        const grid = await server.transport(timeout);
        if (grid === null) return this;
        // The shared grid is affine by construction (`/transport_set` is an
        // origin and one tempo), so joining one *declares the map affine*: the
        // map is replaced by that single segment rather than gaining a
        // breakpoint. A map with a tempo curve phase-aligns by sample instead.
        this.tempoMapHeld = new TempoMap(grid.tempo);
        this.wakeSoon();
        if (this.timebase instanceof SampleClockTimebase) {
            // in seconds, which another rate of the server's leaves where they are
            const origin = samplesToSecs(grid.originSample, this.timebase.sampleRate);
            this.transport = { kind: "sample", origin, tempo: grid.tempo };
            return this;
        }
        // The grid's origin is a sample; a wall-clock clock cannot read that
        // axis, so the `/clock_query` anchor maps it to Unix time -- the same
        // core conversion the server uses, so both grids are one grid.
        const anchor = await server.request("/clock_query", [], {
            expect: ["/clock_query.reply"],
            timeout,
        });
        const sample0 = Number(anchor.args[0]);
        const rate = Number(anchor.args[1]);
        const unix0 = Number(anchor.args[2]);
        this.transport = {
            kind: "wall",
            origin: unix0 + samplesToSecs(grid.originSample - sample0, rate),
            tempo: grid.tempo,
        };
        return this;
    }

    /**
     * Stops following a joined transport: `quant` snaps against this clock's
     * own elapsed beats again. The tempo the grid set is kept -- leaving the
     * grid is not a tempo change.
     */
    leaveTransport(): this {
        this.transport = null;
        return this;
    }

    /** Whether this clock is following a shared transport grid. */
    get joined(): boolean {
        return this.transport !== null;
    }

    /**
     * The current position, in beats, on the grid `quant` snaps to: the shared
     * transport's when joined, else this clock's own elapsed beats.
     *
     * The two are deliberately different axes. The clock's beat starts when
     * *it* starts; the shared one is the conductor's, running whether this
     * page is playing or not -- which is exactly what makes two pages started
     * seconds apart agree on where the next bar falls.
     */
    gridBeat(): number {
        const grid = this.transport;
        if (grid === null) return this.beats();
        if (grid.kind === "sample") {
            // Joined as "sample" only on a sample timebase, which is fixed.
            return (this.timebase.now() - grid.origin) * grid.tempo;
        }
        return (Date.now() / 1000 - grid.origin) * grid.tempo;
    }

    // ---- scheduling ----

    /**
     * The id this item is queued under, minted on first use. The queue holds
     * flat numbers; the map back to the item lives here, which is what keeps
     * the coroutine driver in the language.
     */
    private idOf(item: Schedulable): number {
        const key = item as unknown as object;
        let id = this.ids.get(key);
        if (id === undefined) {
            id = this.nextId++;
            this.ids.set(key, id);
        }
        return id;
    }

    private push(beat: number, item: Schedulable): void {
        const id = this.idOf(item);
        const entry = this.items.get(id);
        if (entry === undefined) this.items.set(id, { item, queued: 1 });
        else entry.queued += 1;
        this.queue.push(beat, id);
    }

    /**
     * The item a popped id stands for, dropping the reference once no queued
     * entry needs it.
     */
    private take(id: number): Schedulable | null {
        const entry = this.items.get(id);
        if (entry === undefined) return null;
        entry.queued -= 1;
        if (entry.queued <= 0) this.items.delete(id);
        return entry.item;
    }

    /**
     * Schedules `item` to run `delayBeats` from the current beat. Safe from
     * inside a running routine.
     */
    sched(delayBeats: number, item: Schedulable): this {
        this.push(this.beats() + delayBeats, item);
        this.wakeSoon();
        return this;
    }

    /** Schedules `item` at an absolute `beat`. */
    schedAbs(beat: number, item: Schedulable): this {
        this.push(beat, item);
        this.wakeSoon();
        return this;
    }

    /**
     * Pumps **after** the call that scheduled has returned, never inside it.
     *
     * An item due now used to be resumed on the scheduling call's own stack,
     * so `play()` on a running clock ran the routine's first pass *before it
     * returned* -- where the Python client pushes and lets its own thread pick
     * the routine up, so `play()` returns first. That is what
     * `Routine.run(function* () { ... })` needs: the name is bound by the
     * assignment this call is on the right-hand side of, and a first pass that
     * runs before it exists cannot read it.
     *
     * A microtask is the whole of the fix, and it is deliberately *not* the
     * ticker: an item with no wait left is due, and making it wait for a tick
     * would be saying it is not. Nothing about the timing moves -- a beat is
     * computed from the timebase, not counted in wakes -- so the item still
     * runs at the beat it was scheduled for. The clock's own pacing already
     * lives off the page thread (`workerTicker`); this is about which *stack*
     * resumes a generator, which is always the page's, since a routine closes
     * over page objects a worker cannot be handed.
     *
     * Inside a wake there is nothing to defer: `pump`'s loop re-reads the queue
     * before it sleeps, so a routine scheduling from its own body is already
     * picked up by the turn it is running in.
     */
    private wakeSoon(): void {
        if (this.pumping) return;
        queueMicrotask(() => this.pump());
    }

    /**
     * Schedules a routine (or callable), snapping its start to a beat grid.
     *
     * `quant` starts it on the next beat that is a multiple of it (`4` = the
     * next bar in 4/4); 0 or undefined starts it now. The grid is the clock's
     * own elapsed beats, or a shared one once the clock has joined a transport
     * (`joinTransport`) -- which is what makes several clients start together.
     */
    play<T extends Schedulable>(item: T, quant?: number): T {
        this.sched(quant ? quantDelay(this.gridBeat(), quant) : 0, item);
        return item;
    }

    /**
     * Starts this clock, lets it run for `seconds`, and stops it.
     *
     * The reference client's `TempoClock.run`, which blocks the calling thread
     * for that long; here the wait is a promise, because a page has one thread
     * and blocking it would stop the very clock this is driving. Everything
     * else is the same: a convenience over `start`/`stop` for a script whose
     * whole life is one stretch of playing.
     */
    async run(seconds: number): Promise<this> {
        this.start();
        await new Promise((resolve) => setTimeout(resolve, seconds * 1000));
        return this.stop();
    }

    /** Drops every item currently queued. */
    clear(): this {
        this.queue.clear();
        this.items.clear();
        this.ticker.cancel();
        return this;
    }

    /**
     * Removes one scheduled `item` (by identity), leaving the rest in order --
     * how a playhead stops or seeks without clearing everything else.
     */
    unsched(item: Schedulable): this {
        const id = this.ids.get(item as unknown as object);
        if (id === undefined) return this;
        const removed = this.queue.remove(id);
        const entry = this.items.get(id);
        if (entry !== undefined) {
            entry.queued -= removed;
            if (entry.queued <= 0) this.items.delete(id);
        }
        this.pump();
        return this;
    }

    // ---- driving ----

    /**
     * Begins the real-time driver. Idempotent.
     *
     * A restart resumes where `stop` left the beat, so what is still queued
     * keeps its place in the music. (The Python client restarts the beat axis
     * at zero instead, which leaves queued items an unplayable stretch in the
     * future; a browser transport is a pause button, so this one holds the
     * position.)
     */
    start(): this {
        if (this.timebase instanceof LogicalTimebase) {
            // Offline: no ticker. The clock is placed on the run's current
            // second, and a render drives it from there.
            if (this.monoStart === null || this.halted) {
                this.monoStart = this.timebase.now() - this.beats2secs(this.logicalBeat);
            }
            this.timebase.join(this);
            this.halted = false;
            this.running = true;
            return this;
        }
        if (this.running) return this;
        this.running = true;
        this.mode = "rt";
        // Both origins are placed so `beats()` continues from where the clock
        // was stopped. A beat's position in seconds is measured from the beat
        // axis' zero, so resuming at beat *b* puts the origins `beats2secs(b)`
        // seconds in the past -- the wall one too, or the timetag of the first
        // event after a restart would be that far off.
        const held = this.beats2secs(this.logicalBeat);
        this.monoStart = this.timebase.now() - held; // the pacing origin
        this.unixStart = Date.now() / 1000 - held; // the wall origin, for timetags
        this.pump();
        return this;
    }

    /**
     * The **offline drive**: wakes whatever is due next, with no sleeping and
     * no wall clock at all.
     *
     * Offline, physical time is a `LogicalTimebase` and every clock on it has
     * its origin there, as a live clock has its origin on the monotonic clock.
     * Rendering drives **every** clock of that time that is started -- this one
     * is started by rendering it, at the run's current second -- in the order
     * their items fall in seconds, so a script with several clocks renders as
     * it plays. A clock on any other timebase throws: a clock never changes
     * mode, so offline is a clock made on a `LogicalTimebase` -- which every
     * clock of an offline session is.
     *
     * Returns when nothing is due (or the next item falls after `untilBeat`, a
     * beat of this clock). What the routines emit lands wherever their `Server`
     * puts it; against a score carrier that is a score, which is what makes a
     * session written for a live take renderable without changing a line of it.
     *
     * `untilBeat` is required for an endless source: an infinite pattern
     * never drains on its own, and nothing here is watching a clock to stop
     * it.
     *
     * `maxSteps` bounds the number of **resumes**, throwing once it is passed.
     * It defaults to no bound, which is the right default: a long offline
     * render of a real score is meant to run for a long time. It is for the
     * caller who knows its source might never end -- a render of an endless
     * event pattern (`render`) -- because a routine cannot report that
     * itself: a routine that throws loses its own place and nothing else, so a
     * guard inside one is swallowed by design.
     *
     * Synchronous on purpose, where everything else in this client that waits
     * is a promise: nothing is being waited *for*. A render occupies the page
     * for as long as it takes and then returns, the way a long loop does.
     */
    render(untilBeat?: number, { maxSteps }: { maxSteps?: number } = {}): this {
        const timebase = this.timebase;
        if (!(timebase instanceof LogicalTimebase)) {
            throw new Error(
                `TempoClock.render drives a clock on a LogicalTimebase, and this one is on a `
                + `${timebase.constructor.name}: a clock's timebase is fixed when it is made, so it `
                + `cannot be switched to offline time for a render. Make the clock in an offline `
                + `session (Session.nrt()), or with new TempoClock(1, { timebase: new LogicalTimebase() })`,
            );
        }
        if (this.monoStart === null || this.halted) this.start();
        const until = untilBeat === undefined
            ? undefined
            : this.monoStart! + this.beats2secs(untilBeat);
        driveOffline(timebase, until, maxSteps);
        return this;
    }

    /**
     * One step of an offline run, for `driveOffline`: the second this clock's
     * next item falls on, or `undefined` when it has nothing due to wake.
     *
     * @internal
     */
    offlineDue(): number | undefined {
        if (this.halted || this.monoStart === null || this.frozenAt !== null) return undefined;
        const beat = this.queue.peekTime();
        return beat === undefined ? undefined : this.monoStart + this.beats2secs(beat);
    }

    /**
     * Wakes this clock's next item, for `driveOffline`, which has already moved
     * the run's time onto it.
     *
     * @internal
     */
    offlineWake(): void {
        const beat = this.queue.peekTime();
        if (beat === undefined) return;
        const due = this.queue.popDue(beat);
        if (due === undefined) return;
        const item = this.take(due[1]!);
        this.mode = "nrt";
        this.logicalBeat = due[0]!;
        if (item !== null) this.wake(item, due[0]!);
    }

    /** @internal */
    offlineDone(): void {
        if (this.mode === "nrt") this.mode = "stopped";
    }

    /**
     * Stops the driver, holding the beat it reached. What is queued stays
     * queued: `stop`/`start` is a transport, not a reset -- `clear` is the
     * reset.
     */
    /**
     * This clock, made ready for an ambient play to sound on it.
     *
     * **A play sounds.** A live clock nobody has started yet is started here --
     * the guarantee the default clock already gives, extended to the clock of a
     * session that was activated and never started, where a play used to
     * schedule onto a clock that was not running, return a healthy handle, and
     * never sound. Two clocks are left as they are: an offline one, which its
     * render drives, and one stopped on purpose, which keeps its place until
     * the session starts again -- and there a play says once, now, that it is
     * queued rather than sounding.
     *
     * @internal
     */
    readyToPlay(): this {
        if (this.timebase instanceof LogicalTimebase || this.running) return this;
        // `stop` keeps the origins, so a clock that has never run is the one
        // that has none.
        if (this.monoStart === null) return this.start();
        if (!this.saidStopped) {
            this.saidStopped = true;
            console.warn(
                "clausters: played onto a stopped clock -- it is queued, and sounds when "
                    + "the clock starts again (session.start())",
            );
        }
        return this;
    }

    stop(): this {
        if (this.timebase instanceof LogicalTimebase) {
            this.logicalBeat = this.beats();
            this.halted = true;
            this.running = false;
            return this;
        }
        // Freeze the beat first: from here `beats()` reports it, because the
        // clock is no longer running. The two origins are deliberately kept --
        // they stay the correct origins of the beat axis a later `start`
        // resumes, and a Server emitting one last event reads them.
        this.logicalBeat = this.beats();
        this.running = false;
        this.mode = "stopped";
        this.ticker.cancel();
        return this;
    }

    /** Stops the driver and releases the ticker (its worker slot). */
    close(): this {
        this.stop();
        this.ticker.close();
        return this;
    }

    /**
     * One turn of the driver: resume everything due, then arm the wake for
     * whatever comes next. Re-entrant calls (a routine scheduling from inside
     * its own wake) are absorbed -- the loop re-reads the queue anyway.
     */
    private pump(): void {
        if (!this.running || this.pumping || this.timebase instanceof LogicalTimebase) return;
        // A frozen clock wakes nothing: its beat is held, so nothing queued
        // falls due until `thaw` moves the origin and pumps again.
        if (this.frozenAt !== null) return;
        this.pumping = true;
        try {
            for (;;) {
                const beat = this.queue.peekTime();
                if (beat === undefined) {
                    this.ticker.cancel();
                    return;
                }
                const wait = this.beats2secs(beat) - (this.timebase.now() - this.monoStart!);
                if (wait > 0) {
                    this.ticker.schedule(wait, () => this.pump());
                    return;
                }
                const due = this.queue.popDue(beat);
                if (due === undefined) return;
                const item = this.take(due[1]!);
                if (item !== null) this.wake(item, due[0]!);
            }
        } finally {
            this.pumping = false;
        }
    }

    /** Resumes `item` at `beat`, rescheduling it by whatever delay it asks for. */
    private wake(item: Schedulable, beat: number): void {
        this.logicalBeat = beat;
        this.located = null;
        // `resume` is the shared one, so the musical clock and the application's
        // cannot come to mean different things by "drive a routine" -- including
        // what a raising one costs, which is its own place in the schedule and
        // nothing else.
        const delta = resume(item, this, { logical: beat });
        const located = this.located;
        this.located = null;
        if (delta !== undefined) this.push((located ?? beat) + delta, item);
    }
}

/**
 * Wakes, in order of seconds, whatever is due across the clocks of the logical
 * time `timebase`: the one routine a non-real-time run has, from which every
 * clock's time is derived. Stops when nothing is due, or at the first item
 * after `until` seconds.
 */
function driveOffline(timebase: LogicalTimebase, until: number | undefined, maxSteps: number | undefined): void {
    let steps = 0;
    try {
        for (;;) {
            let best: [number, TempoClock] | null = null;
            for (const held of [...timebase.clocks]) {
                const clock = held as TempoClock;
                const at = clock.offlineDue();
                if (at !== undefined && (best === null || at < best[0])) best = [at, clock];
            }
            if (best === null || (until !== undefined && best[0] > until)) break;
            if (maxSteps !== undefined && ++steps > maxSteps) {
                throw new Error(
                    `render: still going after ${maxSteps} resumes -- ` +
                        "the source does not end on its own",
                );
            }
            const [at, clock] = best;
            timebase.advanceTo(at);
            const waking = timebase.waking;
            timebase.waking = clock;
            try {
                clock.offlineWake();
            } finally {
                timebase.waking = waking;
            }
        }
    } finally {
        for (const held of timebase.clocks) (held as TempoClock).offlineDone();
    }
}
