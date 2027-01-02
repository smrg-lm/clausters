// What the server sounds, recorded (mirrors
// `clausters/defs/server/recording.py`).
//
// A recording is a **node**: a synth with a `diskOut` in it, which a thread of
// the server writes to a file while the audio goes on. Any signal of a def is
// recorded that way. What is here makes that node for the commonest signal,
// **everything the server plays**: its outputs, as they sound, whoever makes
// the sound and wherever in the tree it is made.
//
// A mixin, composed into `Server` beside `ServerMidi` and the others, so no
// attribute path moves.

import { requireCore } from "../../base/core.ts";
import { sentPath } from "../../base/files.ts";
import { CommandError, ReplyTimeout } from "../../errors.ts";
import type { SoundFileFormat } from "../../soundfile.ts";
import { AddAction, Group, Synth } from "../node.ts";
import { SynthDef } from "../synthdef.ts";
import { diskOut, inPrevious } from "../ugens/index.ts";
import { file_stamp } from "../../core/clausters_core_web.js";
import type { Server } from "./index.ts";

/** The def the node is made from, sent for each recording and freed behind it. */
const RECORDER = "clausters_recorder";

/** What a recording is of: the options of `prepareForRecord` and `record`. */
export interface RecordOptions {
    /**
     * The file, on the server's disk (a page's own storage on the page's
     * engine): a WAV, or a W64 or an RF64 by its extension. One that is there
     * is written over. Without it, it is named by the local time,
     * `clausters-20270101-153012.wav`, in the current folder.
     */
    path?: string;
    /** How many outputs, from the first; every one unless given. */
    channels?: number;
    /**
     * The samples' format, as `diskOut` takes it. `"float"`, which it is
     * unless given, keeps what goes over full scale.
     */
    format?: SoundFileFormat;
    /** How long the server's answer is waited for, in seconds. */
    timeout?: number;
}

/**
 * A recording: the group it is paused by, its node's file, whether the server
 * said each is gone, and why the node was not made.
 */
interface Recorder {
    group: Group;
    path: string;
    ended: boolean;
    emptied: boolean;
    begun: boolean;
    refused: string | null;
    onEnd: () => void;
}

/** Recording what the server sounds; see `Server`. */
export class ServerRecording {
    /**
     * What is being recorded, or is prepared to be.
     *
     * @internal
     */
    recorder?: Recorder | null;

    /**
     * Makes the node that records what the server sounds, **paused**, and
     * resolves to the path of its file: `record` then starts it at once, with
     * no def to compile. The file is made as it starts.
     *
     * The node is at the head of the root group and reads each output as the
     * block before left it, so it records everything that sounds there,
     * whatever is added to the tree after it and wherever. **It follows no
     * transport**: it records in real time, whether one rolls, stops or jumps.
     * Arming a track is another thing, which is the multitrack's and records
     * an input on its timeline.
     *
     * Rejects where one is prepared or recording already, and on an offline
     * score, which is rendered to a file as it is.
     */
    async prepareForRecord(
        this: Server,
        { path, channels, format = "float", timeout }: RecordOptions = {},
    ): Promise<string> {
        if (this.scoring) {
            throw new Error("an offline score is rendered to a file, not recorded: render()");
        }
        if (this.recorder) throw new Error(under(this.recorder.path));
        requireCore("a recording's name");
        const file = sentPath(path ?? `clausters-${file_stamp()}.wav`, this.connection);
        const outputs = Array.from(
            { length: Math.trunc(channels ?? this.sizing.channels) },
            (_, bus) => inPrevious(bus),
        );
        await new SynthDef(RECORDER, diskOut(outputs, { path: file, format })).send(
            this,
            timeout === undefined ? {} : { timeout },
        );
        // paused before the node is in it, so nothing is written until `record`
        const group = new Group({ name: "recorder", action: AddAction.HEAD, server: this });
        group.pause();
        const node = new Synth(RECORDER, undefined, { target: group, server: this });
        this.freeDef(RECORDER);
        const recorder: Recorder = {
            group, path: file, ended: false, emptied: false, begun: false, refused: null, onEnd: () => {},
        };
        const forget = this.onReply(({ addr, args }) => {
            if (addr !== "/node_end" && addr !== "/fail") return;
            const named = Number(addr === "/fail" ? args[2] : args[0]);
            if (named === group.id) recorder.emptied = true;
            if (named === node.id && !recorder.ended) {
                if (addr === "/fail") recorder.refused = String(args[1]);
                recorder.ended = true;
                recorder.onEnd();
            }
            if (recorder.emptied && recorder.ended) forget();
        });
        this.recorder = recorder;
        return file;
    }

    /**
     * Records everything the server sounds, from now until `stopRecording`,
     * and resolves to the path of the file. It makes the node itself where
     * `prepareForRecord`, whose options these are, did not, and goes on with
     * the same file after `pauseRecording`.
     */
    async record(this: Server, options: RecordOptions = {}): Promise<string> {
        if (!this.recorder) await this.prepareForRecord(options);
        else if (options.path !== undefined) throw new Error(under(this.recorder.path));
        const { group, path } = this.recorder!;
        this.recorder!.begun = true;
        group.resume();
        return path;
    }

    /**
     * Leaves what sounds from here on out of the file, until `record`.
     * Returns `this`.
     */
    pauseRecording(this: Server): Server {
        this.recorder?.group.pause();
        return this;
    }

    /**
     * Ends the recording and resolves to the path of its file, closed and
     * whole; `null` where there is none, or one was prepared and never begun,
     * which leaves no file. What frees every node (`freeAll`,
     * `panic`) ends one too, and this then resolves to its path.
     */
    async stopRecording(this: Server, timeout?: number): Promise<string | null> {
        if (!this.recorder) return null;
        const recorder = this.recorder;
        // what frees every synth (`freeAll`) leaves the group
        if (!recorder.emptied) recorder.group.free();
        if (!recorder.ended) {
            // the file is closed as the server lets go of the node
            const secs = timeout ?? this.timeout;
            await new Promise<void>((resolve, reject) => {
                const late = setTimeout(
                    () => reject(new ReplyTimeout(`the recording into ${recorder.path} never ended`)),
                    secs * 1000,
                );
                recorder.onEnd = () => {
                    clearTimeout(late);
                    resolve();
                };
            });
        }
        this.recorder = null;
        if (recorder.refused !== null) {
            throw new CommandError(`nothing was recorded into ${recorder.path}: ${recorder.refused}`);
        }
        await this.sync(timeout);
        return recorder.begun ? recorder.path : null;
    }
}

/** Why another recording is not begun. */
const under = (path: string) => `already recording into ${path}: stopRecording() first`;
