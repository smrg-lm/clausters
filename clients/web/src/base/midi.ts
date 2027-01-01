// MIDI destinations and interfaces (the port of `base/_midiinterface.py`).
//
// The same RT/NRT seam as the OSC side, for MIDI. A `MidiServer` is the
// double-dispatch counterpart of the OSC `Server`: a clock + routine plays the
// *same* `pbind` through it, and which **interface** it holds decides the
// rendering -- `MidiNrtInterface` accumulates a `MidiScore` (in beats) whose
// bytes are a `.mid` or a MIDI 2.0 clip, `MidiRtInterface` sends the notes out
// a MIDI port live.
//
// A *MIDI message* is raw status/data bytes. MIDI carries no timetags: timing
// comes from the clock at emit time.
//
// The **input** side -- a port decoded into message objects and demuxed to
// `MidiFunc` responders -- is `MidiReceiver` at the bottom, the MIDI
// counterpart of the OSC receiving door.
//
// **What the browser shapes differently, and it is one thing.** Web MIDI hands
// a page the ports that already exist and lets it create none, so where the
// Python client's `port` names a *virtual* port to open, here it names an
// existing one to select. Everything above that -- the parsing, the score, the
// event mapping, the dispatch -- is the same client in two languages, and
// `MidiScore` hands back the file's bytes in both, and `MidiServer.write` puts
// them at a path -- the disk under node, the page's own storage in a tab.

import { attempt } from "./attempt.ts";
import { Moment } from "./moment.ts";
import {
    loadCore, MpeAssigner, midiWriteClip, midiWriteSmf, mpeExpressionMessages,
    mpeZoneMessages, requireCore,
} from "./core.ts";
import { writeFileAt } from "./files.ts";
import { event_midi as coreEventMidi, midiParse } from "../core/clausters_core_web.js";
import type { TempoClock } from "./clock.ts";
import type { Event, EventDestination } from "../seq/event.ts";
import type { OscArg, TimedMessage } from "./osc.ts";

/**
 * One MIDI output port: whatever `send`s bytes at an optional
 * `performance.now()` deadline. A Web MIDI `MIDIOutput` is one; so is a test's
 * three-line stand-in, which is the point of naming the shape rather than the
 * browser's class.
 */
export interface MidiOutputPort {
    send(data: Uint8Array | number[], timestamp?: number): void;
    readonly name?: string | null;
    readonly id?: string;
}

/** One MIDI input port: whatever delivers `{data}` events. */
export interface MidiInputPort {
    onmidimessage: ((event: { data: Uint8Array | null }) => void) | null;
    readonly name?: string | null;
    readonly id?: string;
}

/** What `navigator.requestMIDIAccess()` resolves to, as much as is used here. */
export interface MidiPorts {
    readonly inputs: ReadonlyMap<string, MidiInputPort>;
    readonly outputs: ReadonlyMap<string, MidiOutputPort>;
}

/** A decoded channel-voice message: `{type, channel, ...}`, matched by `type`. */
export interface MidiMessage {
    type: string;
    channel: number;
    [field: string]: number | string;
}

// The core's message kinds (`clausters_core::wire::midi::Message`, in the order its
// flat form numbers them) -> (message type name, data-field names). A parsed
// message is `{type, channel, ...}` in the style of mido / the responder layer,
// so `MidiFunc` matches on `type`.
const KINDS: readonly [string, readonly string[]][] = [
    ["note_off", ["note", "velocity"]],
    ["note_on", ["note", "velocity"]],
    ["polytouch", ["note", "value"]],
    ["control_change", ["control", "value"]],
    ["program_change", ["program"]],
    ["aftertouch", ["value"]],
    ["pitchwheel", ["pitch"]],
];
/** The kinds of a note's two ends, as `KINDS` numbers them. */
const NOTE_OFF = 0;
const NOTE_ON = 1;

/** A message's bytes, each kept to a byte, for the core's reader. */
const asBytes = (message: ArrayLike<number>): Uint8Array =>
    Uint8Array.from(Array.from(message, (b) => b & 0xff));

/**
 * Decodes raw channel-voice bytes into a message object (`{type, channel, ...}`),
 * or `null` for a non-channel-voice / malformed message.
 *
 * The bytes are taken apart by the core (`clausters_core::wire::midi::Message`, the
 * reader the server and the MIDI files share): `pitchwheel` combines the two
 * 7-bit data bytes into a single 14-bit `pitch` (0..16383, centre 8192); every
 * other field is a 7-bit value, a data byte read as its seven bits. A message
 * cut short is `null`.
 */
export function parseMidi(message: ArrayLike<number>): MidiMessage | null {
    requireCore("parseMidi");
    const flat = midiParse(asBytes(message), false);
    if (flat.length === 0) return null;
    const [kind, channel, first, second] = flat as unknown as [number, number, number, number];
    const [name, fields] = KINDS[kind]!;
    const msg: MidiMessage = { type: name, channel };
    fields.forEach((field, i) => {
        msg[field] = i === 0 ? first : second;
    });
    return msg;
}

/**
 * The kind a message is as it is played (a note-on of velocity 0 is a
 * note-off), or `undefined` for one that is not a channel voice's.
 */
function played(message: ArrayLike<number>): number | undefined {
    requireCore("a MIDI message's kind");
    const flat = midiParse(asBytes(message), true);
    return flat.length === 0 ? undefined : flat[0];
}

/** Coerces whatever a caller calls a MIDI message into the three raw bytes. */
function messageBytes(message: ArrayLike<number>): [number, number, number] {
    return [
        message.length > 0 ? message[0] & 0xff : 0,
        message.length > 1 ? message[1] & 0xff : 0,
        message.length > 2 ? message[2] & 0xff : 0,
    ];
}

/**
 * Accumulated MIDI events ordered by **beat**. Beats are clock-agnostic; the
 * PPQ chosen at write time maps them to file ticks.
 */
export class MidiScore {
    /** `[beat, bytes]` in insertion order; `sorted` is what a write reads. */
    readonly events: [number, Uint8Array][] = [];

    add(beat: number, message: ArrayLike<number>): void {
        this.events.push([Number(beat), Uint8Array.from(messageBytes(message))]);
    }

    /** Beat order, stable -- a note-off keeps its place before a re-trigger. */
    sorted(): [number, Uint8Array][] {
        return this.events
            .map((e, i) => [e, i] as const)
            .sort((a, b) => a[0][0] - b[0][0] || a[1] - b[1])
            .map(([e]) => e);
    }

    /** The flat `(ticks, msgs)` pair the core's writers take. */
    private ticked(ppq: number): [Uint32Array, Uint8Array] {
        const events = this.sorted();
        const ticks = new Uint32Array(events.length);
        const msgs = new Uint8Array(3 * events.length);
        events.forEach(([beat, bytes], i) => {
            ticks[i] = Math.max(0, Math.round(beat * ppq));
            msgs.set(bytes, 3 * i);
        });
        return [ticks, msgs];
    }

    /**
     * Standard MIDI File (`.mid`) bytes, written by the shared core.
     *
     * The bytes, as the Python client's `to_smf` hands them back. The writer is
     * `clausters-midi`'s, the one the Python client calls, so the two produce
     * the same file.
     */
    toSmf(ppq: number): Uint8Array {
        const [ticks, msgs] = this.ticked(ppq);
        return midiWriteSmf(ticks, msgs, ppq);
    }

    /**
     * MIDI 2.0 Clip File (SMF2CLIP) bytes -- note velocities at 16-bit
     * resolution -- on the same terms as `toSmf`.
     */
    toClip(ppq: number): Uint8Array {
        const [ticks, msgs] = this.ticked(ppq);
        return midiWriteClip(ticks, msgs, ppq);
    }
}

/** Where a `MidiServer`'s messages go: a score offline, a port live. */
export interface MidiInterface {
    readonly isRealtime: boolean;
    emit(beat: number, message: ArrayLike<number>): void;
    close(): void;
}

/**
 * Non-real-time MIDI: accumulates `(beat, message)` into a `MidiScore` to
 * write offline.
 */
export class MidiNrtInterface implements MidiInterface {
    readonly isRealtime = false;
    readonly score = new MidiScore();

    emit(beat: number, message: ArrayLike<number>): void {
        this.score.add(beat, message);
    }

    close(): void {}
}

/**
 * How a real-time interface or a receiver picks its port. `P` is the port's
 * direction -- an output for `MidiRtInterface`, an input for `MidiReceiver`.
 */
export interface MidiPortOptions<P = MidiOutputPort> {
    /**
     * The port: one already obtained, or a name to look for (a
     * case-insensitive substring of the port's name, or its exact id).
     * Omitted, the first port the browser offers.
     */
    port?: string | P;
    /** The ports to look in; `requestMidiPorts()` is called if absent. */
    access?: MidiPorts;
}

/** Resolves a port out of a `MidiPorts`, by name, by id, or first. */
function pickPort<T extends { name?: string | null; id?: string }>(
    ports: ReadonlyMap<string, T>,
    want: string | undefined,
    what: string,
): T {
    const all = [...ports.values()];
    if (all.length === 0) throw new Error(`no MIDI ${what} port is available`);
    if (want === undefined) return all[0];
    const needle = want.toLowerCase();
    const found = all.find(
        (p) => p.id === want || (p.name ?? "").toLowerCase().includes(needle),
    );
    if (found === undefined) {
        const names = all.map((p) => p.name ?? p.id ?? "?").join(", ");
        throw new Error(`no MIDI ${what} port matching "${want}"; have: ${names}`);
    }
    return found;
}

/**
 * The browser's MIDI ports.
 *
 * A page cannot create a port, so this is where every live MIDI leg starts:
 * `navigator.requestMIDIAccess()`, which asks the user once and then hands over
 * the inputs and outputs that exist. Pass the result to `MidiRtInterface.open`
 * or `MidiReceiver` to reuse one grant.
 */
export async function requestMidiPorts(
    options: { sysex?: boolean } = {},
): Promise<MidiPorts> {
    const request = (
        navigator as unknown as {
            requestMIDIAccess?: (o: { sysex: boolean }) => Promise<MidiPorts>;
        }
    ).requestMIDIAccess;
    if (request === undefined) {
        throw new Error("this browser has no Web MIDI (navigator.requestMIDIAccess)");
    }
    return await request.call(navigator, { sysex: options.sysex ?? false });
}

/**
 * Real-time MIDI output through a browser port.
 *
 * Each message is sent at its beat. Where the Python client sleeps a future
 * note-off onto the clock, the browser takes the deadline directly:
 * `MIDIOutput.send(data, timestamp)` schedules against `performance.now()`, so
 * the driver hands over the deadline it has already computed. Timing is still
 * best-effort by design -- the port is the OS's, not ours.
 */
export class MidiRtInterface implements MidiInterface {
    readonly isRealtime = true;
    readonly output: MidiOutputPort;
    /** The port's name, as the browser reports it. */
    readonly port: string;

    constructor(output: MidiOutputPort) {
        this.output = output;
        this.port = output.name ?? output.id ?? "midi-out";
    }

    /** Resolves a port (asking for access if none is passed) and opens on it. */
    static async open(options: MidiPortOptions = {}): Promise<MidiRtInterface> {
        const want = options.port;
        if (want !== undefined && typeof want !== "string") {
            return new MidiRtInterface(want);
        }
        const access = options.access ?? (await requestMidiPorts());
        return new MidiRtInterface(pickPort(access.outputs, want, "output"));
    }

    emit(beat: number, message: ArrayLike<number>): void {
        const now = Moment.current();
        const bytes = Uint8Array.from(messageBytes(message));
        if (now.clock !== null && beat > now.beat + 1e-9) {
            this.output.send(bytes, deadlineMs(now.at(beat - now.beat)));
        } else {
            this.output.send(bytes);
        }
    }

    close(): void {
        // A stop leaves any note-off scheduled past it unsent, which would hang
        // notes on the destination. Send an "all notes off" (CC 123) on every
        // channel -- the standard MIDI panic, so a partial run ends silent.
        for (let ch = 0; ch < 16; ch++) {
            this.output.send(Uint8Array.of(0xb0 | ch, 0x7b, 0));
        }
    }
}

/**
 * A logical moment as a `performance.now()` deadline, which is the clock Web
 * MIDI schedules against. `timeOrigin` is that clock's Unix zero, so the
 * conversion is exact rather than sampled.
 */
function deadlineMs(when: Moment): number {
    return when.instant() * 1000 - performance.timeOrigin;
}

/** How a `MidiServer` renders events. */
export interface MidiServerOptions {
    /** The interface; a fresh `MidiNrtInterface` (a score) by default. */
    interface?: MidiInterface;
    /** The channel notes are played on (0..15). */
    channel?: number;
    /** Ticks per quarter note a written file uses. */
    ppq?: number;
    /** A number of members: the destination is an MPE zone of that many. */
    zone?: number | null;
    /** The upper zone (master channel 15) rather than the lower one. */
    upper?: boolean;
    /** The semitones a member's full bend spans; 48 is the zone's default. */
    bendRange?: number;
}

/** How `MidiServer.write` writes its score. */
export interface MidiWriteOptions {
    /** Ticks per quarter note; the server's own `ppq` by default. */
    ppq?: number;
    /** `"smf"` for a `.mid` (the default), `"clip"` for a MIDI 2.0 clip. */
    fmt?: "smf" | "clip";
}

/** The three-byte messages a core call hands back flat. */
function threes(flat: Uint8Array): Uint8Array[] {
    const out: Uint8Array[] = [];
    for (let i = 0; i + 3 <= flat.length; i += 3) out.push(flat.slice(i, i + 3));
    return out;
}

/**
 * A MIDI destination for event patterns -- the double-dispatch counterpart of
 * the OSC `Server`.
 *
 * A `pbind` played on a clock with this as the destination renders each `Event`
 * as a note on/off pair, handed to the held interface (an NRT score or a live
 * port), and a `"midi"` event as the message its `midicmd` names. Note number
 * from `event.midinote()`, velocity from `event.velocity()` -- an explicit
 * `velocity`, else the amplitude's, never 0, which is a note-off -- and the
 * channel the event's own `channel`, else this destination's.
 *
 * **MPE.** With `zone` (a number of members), the destination is an MPE zone:
 * the lower one (master channel 0, members from 1 up) unless `upper`. The RPN
 * that declares it goes out first -- at the head of the score, or down the port
 * at once -- and each note goes on a member channel of its own (round robin,
 * preferring a free one, reusing the one held longest), preceded by its
 * expression: the event's `bend` in semitones through `bendRange` (48, the
 * zone's default), its `press` (the pressure) and its `slide` (the timbre),
 * 0..1 -- the keys a server's zone names its voice's controls with, so one
 * pattern plays either end. A dimension the event does not state goes back to
 * its rest, so a reused channel does not carry the last note's.
 */
export class MidiServer implements EventDestination {
    readonly interface: MidiInterface;
    readonly channel: number;
    readonly ppq: number;
    readonly bendRange: number;
    private readonly assigner: MpeAssigner | null = null;
    /** `[off beat, channel, key]` of the zone's notes. */
    private held: [number, number, number][] = [];

    constructor(options: MidiServerOptions = {}) {
        this.interface = options.interface ?? new MidiNrtInterface();
        this.channel = (options.channel ?? 0) & 0x0f;
        this.ppq = options.ppq ?? 480;
        this.bendRange = options.bendRange ?? 48.0;
        const zone = options.zone ?? null;
        if (zone !== null) {
            const upper = options.upper ?? false;
            this.assigner = new MpeAssigner(upper, zone);
            for (const message of threes(mpeZoneMessages(upper, zone))) {
                this.interface.emit(0.0, message);
            }
        }
    }

    /** The accumulated `MidiScore`, or `null` on a real-time interface. */
    get score(): MidiScore | null {
        const held = this.interface;
        return held instanceof MidiNrtInterface ? held.score : null;
    }

    playEvent(event: Event): number | null {
        const beat = Moment.current().beat;
        // The messages are the core's render: a note's on and off, a "midi"
        // event's one message, nothing for a rest.
        const keys = event.keysData();
        const answer = JSON.parse(coreEventMidi(JSON.stringify(keys), this.channel));
        if (answer.error) throw new TypeError(answer.error);
        let messages = answer.messages as [number, number[]][];
        if (this.assigner !== null && (keys.type ?? "note") === "note") {
            messages = this.onMember(this.assigner, beat, keys, messages);
        }
        for (const [at, bytes] of messages) {
            this.interface.emit(beat + at, bytes);
        }
        return null;
    }

    /**
     * A note's messages moved onto the member channel the zone assigns it, its
     * expression ahead of its note-on.
     */
    private onMember(
        assigner: MpeAssigner,
        beat: number,
        keys: Record<string, unknown>,
        messages: [number, number[]][],
    ): [number, number[]][] {
        const on = messages.find(([, m]) => played(m) === NOTE_ON);
        if (on === undefined) return messages;
        const key = on[1][1];
        // The notes that ended by now free their channels.
        for (const ended of this.held.filter((h) => h[0] <= beat + 1e-9)) {
            assigner.noteOff(ended[1], ended[2]);
            this.held.splice(this.held.indexOf(ended), 1);
        }
        const channel = assigner.noteOn(key);
        if (channel === undefined) return messages;
        const moved = messages.map(
            ([at, m]): [number, number[]] => [at, [(m[0] & 0xf0) | channel, ...m.slice(1)]],
        );
        const off = Math.max(0.0, ...moved.filter(([, m]) => played(m) === NOTE_OFF).map(([at]) => at));
        this.held.push([beat + off, channel, key]);
        const stated = (value: unknown): number | undefined =>
            typeof value === "number" ? value : undefined;
        const expression = mpeExpressionMessages(
            channel, stated(keys.bend) ?? 0.0, this.bendRange,
            stated(keys.press), stated(keys.slide), 74,
        );
        return [
            ...threes(expression).map((m): [number, number[]] => [0.0, [...m]]),
            ...moved,
        ];
    }

    /**
     * Emits a raw MIDI message at the running routine's logical beat -- the MIDI
     * counterpart of `Server.sendBundle` for a raw OSC message.
     */
    sendMessage(message: ArrayLike<number>): null {
        this.interface.emit(Moment.current().beat, message);
        return null;
    }

    /**
     * Writes the accumulated score (NRT only) at `path` as a `.mid`
     * (`fmt: "smf"`) or a MIDI 2.0 clip (`fmt: "clip"`): on the disk under
     * node, in the page's own storage in a tab. Resolves to the path.
     */
    async write(path: string, options: MidiWriteOptions = {}): Promise<string> {
        const score = this.score;
        if (score === null) {
            throw new Error("write() needs a MidiServer with a MidiNrtInterface");
        }
        const ppq = options.ppq ?? this.ppq;
        const data = options.fmt === "clip" ? score.toClip(ppq) : score.toSmf(ppq);
        await writeFileAt(path, new Uint8Array(data) as Uint8Array<ArrayBuffer>);
        return path;
    }

    /**
     * The two OSC verbs a destination is asked for. A MIDI port carries no
     * OSC, so both are errors rather than silent no-ops: an `"osc"` event on
     * a `MidiServer` is a mistake, and one that says so is better than one that
     * plays nothing.
     */
    sendMsg(addr: string, ..._args: OscArg[]): void {
        throw new TypeError(`a MidiServer carries no OSC (${addr})`);
    }

    /** As `sendMsg`, for a bundle. */
    sendBundle(messages: readonly TimedMessage[]): void {
        throw new TypeError(
            `a MidiServer carries no OSC (${messages.length} messages)`,
        );
    }

    close(): void {
        this.interface.close();
    }
}

/** How a `MidiReceiver` opens and dispatches. */
export interface MidiReceiverOptions extends MidiPortOptions<MidiInputPort> {
    /** Dispatch through this clock instead of inline on the message event. */
    clock?: TempoClock | null;
}

/** What a receiver hands a handler: the decoded message and the port's name. */
export type MidiHandler = (message: MidiMessage, src: string) => void;

/**
 * A MIDI **input** port that demuxes to registered handlers -- the transport
 * under `MidiFunc`.
 *
 * It takes one of the browser's input ports (the page cannot make one), decodes
 * each message with `parseMidi`, and calls every registered handler with
 * `(message, src)` -- `src` being the port's name. Dispatch is inline on the
 * message event by default, or through `clock.sched` when a clock is given; the
 * golden rule holds either way, a handler must not block its thread.
 */
export class MidiReceiver {
    /** The port's name once started, the requested one before that. */
    port: string;
    clock: TempoClock | null;
    private readonly want: MidiReceiverOptions;
    private input: MidiInputPort | null = null;
    private handlers: MidiHandler[] = [];

    constructor(options: MidiReceiverOptions = {}) {
        this.want = options;
        this.clock = options.clock ?? null;
        this.port = typeof options.port === "string" ? options.port : "";
    }

    /** Resolves the port (asking for access if none was passed) and listens. */
    async start(): Promise<this> {
        if (this.input !== null) return this;
        // Each message is taken apart by the core, so it is loaded before the
        // first one can arrive.
        await loadCore();
        const want = this.want.port;
        if (want !== undefined && typeof want !== "string") {
            this.input = want;
        } else {
            const access = this.want.access ?? (await requestMidiPorts());
            this.input = pickPort(access.inputs, want, "input");
        }
        this.port = this.input.name ?? this.input.id ?? "midi-in";
        this.input.onmidimessage = (event) => {
            if (event.data === null) return;
            const msg = parseMidi(event.data);
            if (msg !== null) this.dispatch(msg);
        };
        return this;
    }

    /** Stops listening. The port itself belongs to the browser, not to us. */
    stop(): this {
        if (this.input !== null) {
            this.input.onmidimessage = null;
            this.input = null;
        }
        return this;
    }

    /** `stop`, under the name every other closable thing here answers to. */
    close(): this {
        return this.stop();
    }

    /**
     * Registers `handler(message, src)`, called for every decoded channel-voice
     * message. Returns the handler so it can later be `remove`d.
     */
    add(handler: MidiHandler): MidiHandler {
        this.handlers.push(handler);
        return handler;
    }

    remove(handler: MidiHandler): void {
        const at = this.handlers.indexOf(handler);
        if (at >= 0) this.handlers.splice(at, 1);
    }

    private dispatch(msg: MidiMessage): void {
        for (const handler of [...this.handlers]) {
            if (this.clock !== null) {
                this.clock.sched(0, () => {
                    handler(msg, this.port);
                });
            } else {
                attempt(() => handler(msg, this.port));
            }
        }
    }
}
