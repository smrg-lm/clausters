// What the server's MIDI plays, and what of it is recorded (mirrors
// `clausters/defs/server/midi.py`).
//
// A **binding** is routing: a MIDI channel (or an MPE zone) writes its notes
// and channel messages on an **event bus**, and whatever reads that bus plays
// them -- a `Voices` node, a plugin's node, or several. The binding is the
// server's, not this handle's: the same binding hears the server's live MIDI
// input (`--midi`) and the MIDI messages a transport's event lane plays
// (`laneSet`'s `midi` and `ump` lists), and a server with a data directory
// keeps it across restarts. So a binding is made once, wherever the notes come
// from, and `midiQuery` reads back what a server already has.
//
// `midiUmp` plays MIDI 2.0 packets now, as the live input plays its messages.
// `midiRecord` keeps what comes in while a transport rolls, bound or not, and
// `midiRecordStop` writes it as a MIDI file.
//
// A mixin, composed into `Server` beside `ServerQueries`, `ServerStreams` and
// `ServerTransport`, so no attribute path moves.

import { sentPath } from "../../base/files.ts";
import type { MsgArg } from "../../base/osc.ts";
import type { TempoMap } from "../../base/time.ts";
import { AddAction, ROOT_NODE_ID, nodeId } from "../node.ts";
import type { NodeLike } from "../node.ts";
import type { Server } from "./index.ts";

/**
 * One binding, as {@link ServerMidi.midiQuery} reads it back.
 *
 * `kind` is `"channel"` for a binding of one channel and `"zone"` for an MPE
 * zone, whose `channel` is its master and whose `members` is how many member
 * channels the device last said it has (0 for a channel). `instrument` is the
 * def an instrument binding made its node of, empty for a channel routed to a
 * bus. `controls` maps each selector that names a control -- `note`, `vel` and
 * `gate`, then `bend`, `pressure`, `poly`, `timbre`, `lift` and `ccN` where
 * mapped -- to the name it drives. `timbreCc` is a zone's timbre controller,
 * `null` on a channel. `bus` is the event bus the binding writes, and `node`
 * the node an instrument binding made (`null` for a routed one, and for a
 * GraphDef's, whose notes are its voice slots).
 */
export interface MidiBinding {
    kind: string;
    channel: number;
    members: number;
    instrument: string;
    target: number;
    action: number;
    gate: boolean;
    controls: Record<string, string>;
    timbreCc: number | null;
    bus: number | null;
    node: number | null;
}

/** Where an instrument binding's node goes: `midiBind`'s options. */
export interface MidiBindOptions {
    /** The node it is added against: the root group unless given. */
    target?: NodeLike;
    /** How: `AddAction.HEAD` unless given. */
    action?: AddAction;
}

/** A binding as one line: where, the instrument, and what each selector drives. */
export function formatMidiBinding(binding: MidiBinding): string {
    const where = binding.kind === "zone"
        ? `zone on ${binding.channel} (${binding.members} members)`
        : `channel ${binding.channel}`;
    const mapped = Object.entries(binding.controls)
        .map(([selector, name]) => `${selector} -> ${name}`)
        .join(", ");
    const what = binding.instrument || `bus ${binding.bus}`;
    return `${where}: ${what} [${mapped}]`;
}

/**
 * One `/midi_query.reply`: `kind channel members instrument target addAction
 * gate`, then `selector name` pairs, a zone's `timbreCc <int>`, the `bus
 * <int>` it writes and an instrument binding's `node <int>`. A `"none"` reply -- a channel asked for and bound to nothing -- is
 * `null`.
 */
export function parseMidiBinding(args: readonly unknown[]): MidiBinding | null {
    if (String(args[0]) === "none") return null;
    const binding: MidiBinding = {
        kind: String(args[0]),
        channel: Number(args[1]),
        members: Number(args[2]),
        instrument: String(args[3]),
        target: Number(args[4]),
        action: Number(args[5]),
        gate: Number(args[6]) !== 0,
        controls: {},
        timbreCc: null,
        bus: null,
        node: null,
    };
    for (let i = 7; i + 1 < args.length; i += 2) {
        const selector = String(args[i]);
        if (selector === "timbreCc") binding.timbreCc = Number(args[i + 1]);
        else if (selector === "bus") binding.bus = Number(args[i + 1]);
        else if (selector === "node") binding.node = Number(args[i + 1]);
        else binding.controls[selector] = String(args[i + 1]);
    }
    return binding;
}

/** A packet's 32-bit word as the signed int32 OSC carries, the same bits. */
function int32(word: number): number {
    return Math.trunc(word) | 0;
}

/**
 * The MIDI half of `Server`. Composed into `Server`; never used alone.
 *
 * The bindings are sent and not awaited, like `Node.map`: the server takes
 * them in order, so a lane set after a bind plays through it, and one it
 * refuses -- an instrument it does not hold, a channel a zone covers --
 * answers `/fail`.
 */
export class ServerMidi {
    /**
     * Routes MIDI `channel` (`/midi_bind`), 0-255: 16 for each of the
     * server's MIDI ports (a native one's `--midi`), the first's 0-15 and the
     * second's 16-31, or for each group of a MIDI 2.0 packet.
     *
     * Given an event bus (a number), the channel writes there and makes
     * nothing: whatever reads that bus plays it -- a `Voices` node or a
     * plugin's node whose `notes` names it, or several. Given a def's name,
     * the binding makes the reader too, at `target` by `action`, on an event
     * bus of its own, and frees it with the binding: a `Voices` node of 16
     * voices of a SynthDef or a FaustDef (its voice map is the binding's
     * `midiMap`), or a plugin's node. A GraphDef is the exception: each note
     * is one more of its voice slots. The binding reaches both the live input
     * and a transport lane's MIDI messages; binding a channel again replaces
     * it.
     */
    midiBind(
        this: Server,
        channel: number,
        instrument: string | number,
        options: MidiBindOptions = {},
    ): Server {
        if (typeof instrument === "number") {
            this.sendMsg("/midi_bind", ["i", Math.trunc(channel)], ["i", Math.trunc(instrument)]);
            return this;
        }
        const { target = ROOT_NODE_ID, action = AddAction.HEAD } = options;
        this.sendMsg(
            "/midi_bind",
            ["i", Math.trunc(channel)],
            ["s", String(instrument)],
            ["i", nodeId(target)],
            ["i", action],
        );
        return this;
    }

    /**
     * Routes an **MPE zone** (`/midi_bindZone`) as `midiBind` routes a
     * channel: the lower zone on master channel 0 (members ascending from 1)
     * or the upper on 15 (descending from 14), `members` member channels, 0
     * to wait for the device's own layout -- which wins when it arrives. Each
     * note's own channel's bend, pressure and timbre are its own: a `Voices`
     * node's voice starts with `freq`, `amp`, `press` (the pressure) and
     * `slide` (the timbre) -- the built-in `default`'s controls -- so a def
     * with those controls plays all three with no `midiMap`. Refused when the
     * zone would reach a channel `midiBind` holds.
     */
    midiBindZone(
        this: Server,
        master: number,
        members: number,
        instrument: string | number,
        options: MidiBindOptions = {},
    ): Server {
        if (typeof instrument === "number") {
            this.sendMsg(
                "/midi_bindZone",
                ["i", Math.trunc(master)],
                ["i", Math.trunc(members)],
                ["i", Math.trunc(instrument)],
            );
            return this;
        }
        const { target = ROOT_NODE_ID, action = AddAction.HEAD } = options;
        this.sendMsg(
            "/midi_bindZone",
            ["i", Math.trunc(master)],
            ["i", Math.trunc(members)],
            ["s", String(instrument)],
            ["i", nodeId(target)],
            ["i", action],
        );
        return this;
    }

    /**
     * Removes `channel`'s binding (`/midi_unbind`), freeing the node an
     * instrument binding made; on a zone's master, the zone's binding.
     */
    midiUnbind(this: Server, channel: number): Server {
        this.sendMsg("/midi_unbind", ["i", Math.trunc(channel)]);
        return this;
    }

    /**
     * Routes one kind of message on an instrument binding's `channel` to the
     * control `name` of the node it made (`/midi_map`) -- on a `Voices` node,
     * an entry of its voice map (`Voices.voiceMap`). `selector` is `"note"` (the
     * frequency control), `"vel"` (the amplitude), `"gate"` (the gate
     * control), `"bend"`, `"pressure"` (channel aftertouch), `"poly"`
     * (per-note aftertouch, to the note's voice), `"lift"` (note-off
     * velocity) or `"ccN"` (control change `N`); on a zone's master,
     * `"timbre"` too, with `cc` the controller that carries it (74 unless
     * given). A channel routed to a bus has nothing to map: map on the node
     * that reads it.
     */
    midiMap(this: Server, channel: number, selector: string, name: string, cc?: number): Server {
        const args: MsgArg[] = [["i", Math.trunc(channel)], ["s", String(selector)], ["s", String(name)]];
        if (cc !== undefined) args.push(["i", Math.trunc(cc)]);
        this.sendMsg("/midi_map", ...args);
        return this;
    }

    /**
     * Plays MIDI 2.0 packets now (`/midi_ump`), each number one 32-bit word of
     * a Universal MIDI Packet, as the live input plays its messages: a note,
     * controller, pressure, bend or program change through its channel's
     * binding at its own resolution (a 16-bit velocity, 32-bit values), and a
     * per-note bend or controller to the voice sounding on its channel and
     * key. Any other packet plays nothing.
     */
    midiUmp(this: Server, ...words: number[]): Server {
        this.sendMsg("/midi_ump", ...words.map((w): MsgArg => ["i", int32(w)]));
        return this;
    }

    /**
     * Records the MIDI that comes in while a transport rolls
     * (`/midi_record`): the live input's messages and `midiUmp`'s, on every
     * channel, bound to something or not. `recording` is a number of yours
     * that names it until `midiRecordStop`; one under way rejects.
     *
     * The time is the transport's, as it is for a `diskOut` in the group it
     * governs: the time it spends stopped is left out and the passes of a loop
     * follow one another, so notes and sound recorded together stay together.
     * The file starts the first time the transport is at `position`, in
     * samples, or where it is now. `transport` is this handle's unless given.
     */
    async midiRecord(
        this: Server,
        recording: number,
        position: number | null = null,
        { transport, timeout }: { transport?: number; timeout?: number } = {},
    ): Promise<Server> {
        const args: MsgArg[] = [
            ["i", Math.trunc(recording)],
            ["i", Math.trunc(transport ?? this.transportId)],
        ];
        if (position !== null) args.push(["h", Math.trunc(position)]);
        await this.command("/midi_record", args, timeout);
        return this;
    }

    /**
     * Ends a recording and writes it to `path` as a Standard MIDI File
     * (`/midi_recordStop`), or throws it away with none.
     *
     * `tempo` is what the file's beats are counted by from its start: a
     * `TempoMap`, or beats a second. With none it is the transport's own
     * (`transportSet`), or 120 a minute; it moves no message in time. `late`
     * is how many samples earlier than it came each message is written: what
     * the player was hearing was that late. A key still down is let go at the
     * end of the file. The path is one of the server's disk, and a relative
     * one is `Buffer.read`'s.
     */
    async midiRecordStop(
        this: Server,
        recording: number,
        path: string | null = null,
        { tempo, late = 0, timeout }: { tempo?: TempoMap | number; late?: number; timeout?: number } = {},
    ): Promise<Server> {
        const map = tempo === undefined
            ? ""
            : typeof tempo === "number"
                ? JSON.stringify([{ beats: 0, tempo }])
                : tempo.dump();
        await this.command(
            "/midi_recordStop",
            [
                ["i", Math.trunc(recording)],
                path === null ? "" : sentPath(path, this.connection),
                map,
                ["h", Math.trunc(late)],
            ],
            timeout,
        );
        return this;
    }

    /**
     * The server's MIDI bindings (`/midi_query`), by channel: every one, or
     * those of `channels`, a channel bound to nothing left out. A zone is
     * listed under its master.
     */
    async midiQuery(this: Server, channels: number[] = [], timeout?: number): Promise<Map<number, MidiBinding>> {
        const replies = await this.requestBatch(
            "/midi_query",
            channels.map((c): MsgArg => ["i", Math.trunc(c)]),
            { reply: "/midi_query.reply", timeout },
        );
        const out = new Map<number, MidiBinding>();
        for (const msg of replies) {
            const binding = parseMidiBinding(msg.args);
            if (binding !== null) out.set(binding.channel, binding);
        }
        return out;
    }
}
