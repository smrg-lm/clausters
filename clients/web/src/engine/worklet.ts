// The AudioWorklet processor: the engine lives here, in pulled mode.
//
// Topology (docs/decisions.md): one wasm instance -- OSC translate + engine --
// inside the AudioWorkletGlobalScope. The main thread compiles the
// WebAssembly.Module (async, off this thread) and passes it through
// processorOptions; the constructor instantiates it *synchronously* with
// initSync, so the processor is live from its first quantum. OSC bytes travel
// over the MessagePort both ways; commands cross into the engine through the
// in-memory ring (inside WebServer). No SharedArrayBuffer, no COOP/COEP.
//
// Each 128-frame render quantum is one WebServer.process call -- a serving
// turn (ring, streams, garbage, async results) before each 64-frame engine
// block, so command pacing stays fine and deterministic (see
// crates/clausters-server/tests/headless.rs, which drives the same path natively).

import "./worklet-shim.ts";
import { initSync, WebServer } from "./clausters_web.js";
import { linkFaustModule } from "./faust-link.ts";
import type { EngineExports } from "./faust-link.ts";

// Port protocol, both directions tagged by `type`:
//   main -> worklet: {type:"osc", data, peer}  one complete OSC packet (bytes),
//                        tagged with which of the page's clients authored it
//                    {type:"clock"}       ask for the sample clock
//                    {type:"buffer_load", index, channels, sampleRate, data}
//                        install samples decoded on the main thread as buffer
//                        `index` (a file fetched by URL, decoded by the server
//                        crate's own decoder, interleaved floats in here)
//   worklet -> main: {type:"osc", data, peer}  one reply packet (bytes) and
//                        which client it is for, so the page routes it
//                    {type:"clock", clock, frame, epoch}
//                    {type:"nrt-port", port}   the NRT worker's channel; jobs the
//                        engine cannot do itself (reading a soundfile: no
//                        filesystem here) leave through it
//                    {type:"client", port, peer}  a client in another realm (a
//                        worker's session), reached over `port`: it speaks the
//                        same osc/clock/buffer_load messages there, always as
//                        `peer`, and its replies go back over that port
//                    {type:"client-close", peer}  that client is gone: forget it
//                    {type:"keep", folders}  keep defs in these data folders of
//                        the page's storage, the first one written; nothing a
//                        client sent is served until what they hold is loaded
//   worklet -> main: {type:"osc", data, peer}  one reply packet (bytes) and
//                        which client it is for, so the page routes it
//                    {type:"clock", clock, frame, epoch}
//                    {type:"buffer_load", index, ok, message?}  the install's ack
//                    {type:"quit"}        a /server_quit arrived; processor stops
//                    {type:"warning", message}  something is not as asked
//                    {type:"error", message}  fatal; processor stops
type InMessage =
    | { type: "osc"; data: ArrayBuffer; peer: number }
    | { type: "clock" }
    | { type: "nrt-port"; port: MessagePort }
    | { type: "client"; port: MessagePort; peer: number }
    | { type: "client-close"; peer: number }
    | { type: "keep"; folders: string[] }
    | {
          type: "buffer_load";
          index: number;
          channels: number;
          sampleRate: number;
          data: ArrayBuffer;
      };

/** A finished soundfile read (`/buffer_allocRead`). */
type ReadResult =
    | {
          type: "read";
          ticket: number;
          samples: Float32Array;
          channels: number;
          frames: number;
          sampleRate: number;
      }
    | { type: "read"; ticket: number; error: string };

/** A streamed file's shape, learned once. */
type ShapeResult =
    | { type: "shape"; ticket: number; channels: number; sampleRate: number; frames: number }
    | { type: "shape"; ticket: number; error: string };

/** One span of a file being streamed by a `DiskIn`. */
type SpanResult =
    | { type: "span"; ticket: number; samples: Float32Array; frames: number }
    | { type: "span"; ticket: number; error: string };

/** A compiled Faust def, ready to link into the engine. */
type FaustResult =
    | { type: "faust"; ticket: number; bytes: ArrayBuffer; json: string }
    | { type: "faust"; ticket: number; error: string };

/** The acknowledgement of a `DiskOut` flush. */
type RecordResult = { type: "record"; ticket: number; error?: string };

/** The acknowledgement of one run of a `/buffer_write`, or its failure. */
type WriteResult = { type: "write"; ticket: number; error?: string };

/** What the data folders hold, read for the engine's def store. */
type StoreResult = { type: "store"; ticket: number; files: KeptFile[]; error?: string };

/** The acknowledgement of a run of records written in the page's storage. */
type KeepResult = { type: "keep"; ticket: number; error?: string };

/** A file of a data folder: with no `text`, one that is not there any more. */
interface KeptFile {
    path: string;
    text?: string;
}

/** What the NRT worker sends back. */
type NrtResult =
    | {
          type: "read";
          ticket: number;
          samples: Float32Array;
          channels: number;
          frames: number;
          sampleRate: number;
      }
    | { type: "read"; ticket: number; error: string }
    | { type: "span"; ticket: number; samples: Float32Array; frames: number }
    | { type: "span"; ticket: number; error: string }
    | { type: "record"; ticket: number; error?: string }
    | { type: string; ticket: number; [k: string]: unknown };

/** The unit a disk stream moves in: a tenth of a second at 48 kHz. Smaller
 *  means more messages for the same audio; larger means a longer wait before a
 *  stream that just opened has anything to play. */
const DISK_SPAN_FRAMES = 4800;

interface ProcessorOptions {
    module: WebAssembly.Module;
    channels: number;
    unixEpoch: number;
    /** The page's `/bus_stream` ceiling; the engine's default stands when unset. */
    maxStreamBuses?: number;
}

class ClaustersProcessor extends AudioWorkletProcessor {
    channels: number;
    epoch: number;
    server: WebServer;
    interleaved: Float32Array;
    // packets awaiting ring space (backpressure), each with its author's tag
    pending: { peer: number; bytes: Uint8Array }[];
    dead: boolean;
    /** The NRT worker's channel, once the page hands one over. */
    nrt: MessagePort | null;
    /**
     * The clients in other realms, by their tag: a worker's session speaks to
     * this engine over its own port, so its replies go there rather than
     * through the page's main thread.
     */
    clients: Map<number, MessagePort>;
    /** Jobs out with the Worker: ticket -> the buffer the result installs to. */
    outstanding: Map<number, number>;
    /** The `/buffer_write` being handed over, a run per turn. */
    writing: { ticket: number; frames: number; at: number } | null;
    /** Where that write goes and in what format -- constant for its whole run. */
    write: {
        path: string;
        container: string;
        channels: number;
        sampleRate: number;
        format: string;
    } | null;
    /** `DiskIn` streams: where each one has read to, and what it could not
     *  hand over yet. */
    spans: Map<
        number,
        { frame: number; held: Float32Array | null; waiting: boolean; ended: boolean }
    >;
    /** `DiskOut` streams: where each one is being written. */
    recording: Map<number, { path: string; format: string; channels: number; waiting: boolean }>;
    /** The data folders being read for the def store, while they are. */
    loading: string[] | null;
    /** Runs of records on their way to the page's storage. */
    keeping: number;
    /**
     * The replies made while a record was on its way: a `/done` says the def
     * is kept, as a native server's does, so it waits for the storage, and
     * what came after it waits behind it.
     */
    held: { peer: number; data: Uint8Array<ArrayBuffer> }[];
    /** The engine instance's own wasm exports: its memory and its table. */
    engine: EngineExports;
    /** Faust compilations out with the Worker. The value is the def's name,
     *  kept for the message a failure reports. */
    compiling: Map<number, string>;
    /** Linked Faust modules, kept alive for the page's life: a def's `compute`
     *  is a slot of the engine's table and the instance owns the function. */
    linked: WebAssembly.Instance[];

    constructor(options: { processorOptions: ProcessorOptions }) {
        super();
        const { module, channels, unixEpoch, maxStreamBuses } = options.processorOptions;
        // `initSync` hands back the instance's own exports. Two of them are
        // not the binding's business and are kept anyway: the linear memory
        // and the indirect function table, which is where a Faust module's
        // `compute` has to land for the engine to call it.
        this.engine = initSync({ module }) as unknown as EngineExports;
        this.channels = channels;
        this.epoch = unixEpoch;
        // sampleRate is the AudioWorkletGlobalScope global: the context rate.
        this.server = new WebServer(sampleRate, channels, unixEpoch);
        // Before anything subscribes: the ceiling is read when a `/bus_stream`
        // arrives, and the page's first canvas may open in the same turn as
        // the boot.
        if (maxStreamBuses !== undefined) this.server.set_max_stream_buses(maxStreamBuses);
        this.interleaved = new Float32Array(128 * channels);
        this.pending = [];
        this.dead = false;
        this.nrt = null;
        this.clients = new Map();
        this.outstanding = new Map();
        this.writing = null;
        this.write = null;
        this.spans = new Map();
        this.recording = new Map();
        this.compiling = new Map();
        this.linked = [];
        this.loading = null;
        this.keeping = 0;
        this.held = [];
        this.port.onmessage = (e) => this.onMessage(e.data as InMessage);
    }

    onMessage(msg: InMessage): void {
        if (msg.type === "osc") {
            this.pending.push({ peer: msg.peer, bytes: new Uint8Array(msg.data) });
        } else if (msg.type === "clock") {
            this.answerClock(this.port);
        } else if (msg.type === "nrt-port") {
            // The page found a Worker to do the work this thread must not: the
            // engine starts handing those jobs out from here on. The channel
            // reaches the Worker directly, so a result does not queue behind
            // the main thread's frames.
            this.nrt = msg.port;
            this.nrt.onmessage = (e: MessageEvent) => {
                const result = e.data as NrtResult;
                if (result.type === "shape") this.onShape(result as ShapeResult);
                else if (result.type === "span") this.onSpan(result as SpanResult);
                else if (result.type === "record") this.onRecorded(result as RecordResult);
                else if (result.type === "write") this.onWritten(result as WriteResult);
                else if (result.type === "faust") this.onFaustResult(result as FaustResult);
                else if (result.type === "store") this.onStore(result as StoreResult);
                else if (result.type === "keep") this.onKept(result as KeepResult);
                else this.onNrtResult(result as ReadResult);
            };
            // A message that cannot be deserialized here arrives as
            // `messageerror`, not as an error anywhere: without this a dropped
            // result is an engine that simply never answers.
            this.nrt.onmessageerror = () =>
                this.port.postMessage({
                    type: "error",
                    message: "a message from the NRT worker could not be deserialized",
                });
            this.nrt.start();
            this.server.delegateJobs();
        } else if (msg.type === "buffer_load") {
            this.bufferLoad(msg, this.port);
        } else if (msg.type === "keep") {
            // the storage is the Worker's to read, and there is none without it
            if (this.nrt === null) return;
            this.loading = msg.folders;
            this.nrt.postMessage({
                type: "store",
                ticket: 0,
                folders: msg.folders,
                kept: JSON.parse(WebServer.storeFiles()),
            });
        } else if (msg.type === "client") {
            this.openClient(msg.peer, msg.port);
        } else if (msg.type === "client-close") {
            this.closeClient(msg.peer);
        }
    }

    /**
     * A client in another realm, from here on reached over `port`. What it
     * sends there is the page's own protocol, minus the jobs the page hands
     * over (`nrt-port`, another `client`): a packet, a clock read, a buffer to
     * install. Its tag is the one the page claimed for it, whatever a message
     * says, so a client cannot speak as another.
     */
    openClient(peer: number, port: MessagePort): void {
        this.closeClient(peer);
        this.clients.set(peer, port);
        port.onmessage = (e: MessageEvent) => {
            const msg = e.data as InMessage | { type: "close" };
            if (msg.type === "osc") {
                this.pending.push({ peer, bytes: new Uint8Array(msg.data) });
            } else if (msg.type === "clock") {
                this.answerClock(port);
            } else if (msg.type === "buffer_load") {
                this.bufferLoad(msg, port);
            } else if (msg.type === "close") {
                this.closeClient(peer);
            }
        };
        port.start();
    }

    /** Forgets a client in another realm; its replies go nowhere after this. */
    closeClient(peer: number): void {
        const port = this.clients.get(peer);
        if (port === undefined) return;
        this.clients.delete(peer);
        port.onmessage = null;
        port.close();
    }

    /** Tells the page and every client in another realm the same news. */
    broadcast(message: { type: "quit" } | { type: "error"; message: string }): void {
        this.port.postMessage(message);
        for (const port of this.clients.values()) port.postMessage(message);
    }

    answerClock(port: MessagePort): void {
        // `frame` is the context's own frame counter read in the same
        // instant as the engine's: their difference is a fixed integer, so
        // a client can map `AudioContext.currentTime` to the engine's
        // sample axis afterwards with no round trip and no drift.
        port.postMessage({
            type: "clock",
            clock: this.server.clock(),
            frame: currentFrame,
            epoch: this.epoch,
        });
    }

    bufferLoad(
        msg: { index: number; channels: number; sampleRate: number; data: ArrayBuffer },
        port: MessagePort,
    ): void {
        // Runs between quanta on this thread -- the thread that owes the
        // next one. So a take is copied in **runs** rather than in one
        // call: measured natively, a whole five-minute stereo take is some
        // fourteen times a quantum's budget, and no count of jobs divides
        // one call. `begin` allocates, each `chunk` costs what it copies,
        // `end` is a pointer swap; nothing is readable under this index
        // until then, so the engine never sees a half-written take.
        try {
            const samples = new Float32Array(msg.data);
            const frames = samples.length / msg.channels;
            const ticket = this.server.bufferLoadBegin(
                msg.index,
                msg.channels,
                msg.sampleRate,
                frames,
            );
            try {
                const run = this.server.installFrames() * msg.channels;
                for (let at = 0; at < samples.length; at += run) {
                    this.server.bufferLoadChunk(
                        ticket,
                        at,
                        samples.subarray(at, Math.min(at + run, samples.length)),
                    );
                }
                this.server.bufferLoadEnd(ticket);
            } catch (e) {
                this.server.bufferLoadCancel(ticket);
                throw e;
            }
            port.postMessage({
                type: "buffer_load",
                index: msg.index,
                ok: true,
            });
        } catch (e) {
            port.postMessage({
                type: "buffer_load",
                index: msg.index,
                ok: false,
                message: String(e),
            });
        }
    }

    /**
     * Hands the engine's next job to the Worker, if there is one waiting. At
     * most one is ever out -- the buffer queue waits on it, which is what keeps
     * `/buffer_*` completing in submission order the way a native server's
     * single NRT thread does.
     */
    pumpDelegated(): void {
        if (this.nrt === null) return;
        const json = this.server.takeDelegated();
        if (json === undefined) return;
        const job = JSON.parse(json) as {
            ticket: number;
            index: number;
            kind: string;
            path: string;
            fileStart: number;
            numFrames: number;
            channels: number[] | number;
            sampleFormat: string;
            sampleRate: number;
            frames: number;
        };
        this.outstanding.set(job.ticket, job.index);
        if (job.kind === "write") {
            // A write leaves in runs and takes several turns: the samples are
            // in this module's memory, and copying a minute of them in one go
            // is 7 ms on the thread that owes the next block. The state is
            // kept here and walked by `pumpWrite`.
            this.writing = { ticket: job.ticket, frames: job.frames, at: 0 };
            this.write = {
                path: job.path,
                container: (job as unknown as { container: string }).container,
                channels: job.channels as number,
                sampleRate: job.sampleRate,
                format: job.sampleFormat,
            };
            // The first run goes out on this same turn: `pumpWrite` is the next
            // call in the serving turn that reached here.
            return;
        }
        if (job.kind === "put") {
            // A file whose bytes are made (a MIDI recording): one message.
            const bytes = new Uint8Array((job as unknown as { bytes: number[] }).bytes);
            this.nrt.postMessage(
                { type: "put", ticket: job.ticket, path: job.path, bytes },
                [bytes.buffer],
            );
            return;
        }
        this.nrt.postMessage({
            type: "read",
            ticket: job.ticket,
            path: job.path,
            fileStart: job.fileStart,
            numFrames: job.numFrames,
            channels: job.channels as number[],
        });
    }

    /**
     * Hands the Worker one run of the outstanding `/buffer_write`.
     *
     * The run is `installFrames` -- the same ceiling a staged *load* copies
     * under, and for the same measurement -- so a long take leaves over as many
     * turns as it needs instead of stalling one. Only the last run carries
     * `final`, and only that one is answered: the runs are ordered by the port,
     * and an early ack arriving after the last run was posted would answer the
     * command before the file exists.
     */
    pumpWrite(): void {
        if (this.nrt === null || this.writing === null || this.write === null) return;
        const run = this.server.installFrames();
        const samples = this.server.writeChunk(this.writing.at, run);
        this.writing.at += run;
        const last = this.writing.at >= this.writing.frames;
        this.nrt.postMessage(
            {
                type: "write",
                ticket: this.writing.ticket,
                path: this.write.path,
                container: this.write.container,
                samples,
                channels: this.write.channels,
                sampleRate: this.write.sampleRate,
                format: this.write.format,
                final: last,
            },
            [samples.buffer],
        );
        if (last) this.writing = null;
    }

    /**
     * The write landed -- the whole of it, since only the last run is answered
     * (or the first one that failed).
     */
    onWritten(result: WriteResult): void {
        if (this.outstanding.get(result.ticket) === undefined) return;
        this.outstanding.delete(result.ticket);
        this.writing = null;
        this.write = null;
        this.server.finishDelegated(result.ticket, result.error);
    }

    /**
     * The Worker answered. The samples are installed here -- they have to be,
     * the buffer pool being this module's memory -- but in runs, under the same
     * ceiling every install pays, and only then is the command answered.
     */
    onNrtResult(result: ReadResult): void {
        const index = this.outstanding.get(result.ticket);
        if (index === undefined) return;
        this.outstanding.delete(result.ticket);
        if ("error" in result) {
            this.server.finishDelegated(result.ticket, result.error);
            return;
        }
        try {
            const ticket = this.server.bufferLoadBegin(
                index,
                result.channels,
                result.sampleRate,
                result.frames,
            );
            try {
                const run = this.server.installFrames() * result.channels;
                const samples = result.samples;
                for (let at = 0; at < samples.length; at += run) {
                    this.server.bufferLoadChunk(
                        ticket,
                        at,
                        samples.subarray(at, Math.min(at + run, samples.length)),
                    );
                }
                this.server.bufferLoadEnd(ticket);
            } catch (e) {
                this.server.bufferLoadCancel(ticket);
                throw e;
            }
            this.server.finishDelegated(result.ticket, undefined);
        } catch (e) {
            this.server.finishDelegated(result.ticket, String(e));
        }
    }

    /**
     * Hands the Worker every Faust def waiting to be compiled.
     *
     * Natively `/def_send faust` goes to a compiler thread and answers late.
     * The page's compiler thread is the Worker, so this is the same hand-off:
     * unlike a soundfile read there is no ordering to keep, so all of them go
     * at once and each answers on its own.
     */
    pumpFaust(): void {
        if (this.nrt === null) return;
        const jobs = JSON.parse(this.server.takeFaustJobs()) as {
            ticket: number;
            name: string;
            kind: string;
            def: string;
            cached: boolean;
        }[];
        for (const job of jobs) {
            this.compiling.set(job.ticket, job.name);
            this.nrt.postMessage({
                type: "faust",
                ticket: job.ticket,
                name: job.name,
                kind: job.kind,
                def: job.def,
                cached: job.cached,
            });
        }
    }

    /**
     * Links a compiled def into the engine and answers the command that asked
     * for it. The linking itself is `faust-link.ts`, shared with the offline
     * renderer, which links into an engine instance of its own.
     */
    onFaustResult(result: FaustResult): void {
        const name = this.compiling.get(result.ticket);
        if (name === undefined) return;
        this.compiling.delete(result.ticket);
        if ("error" in result) {
            this.server.finishFaust(result.ticket, 0, 0, undefined, result.error);
            return;
        }
        try {
            const { instance, compute, init } = linkFaustModule(this.engine, result.bytes);
            // Kept for the page's life: the table holds the functions, and the
            // instance is what owns them.
            this.linked.push(instance);
            this.server.finishFaust(result.ticket, compute, init, result.json, undefined);
        } catch (e) {
            this.server.finishFaust(result.ticket, 0, 0, undefined, `${name}: ${String(e)}`);
        }
    }

    /**
     * Keeps every open disk stream fed or drained.
     *
     * Natively each `DiskIn` has a thread of its own racing the audio thread
     * through a ring. Here the ring is the same and the reader is the Worker,
     * so this is the leg between them: ask what is hungry, ask the Worker for
     * the next span, and hand back what the last answer brought. **How far
     * ahead it reads is the design** -- without shared memory a span has to
     * travel, and an underrun is silence exactly as a slow disk would give.
     *
     * At most one span per stream is in flight, so a slow answer costs latency
     * and never order.
     */
    pumpDisk(): void {
        if (this.nrt === null) return;
        const streams = JSON.parse(this.server.diskPoll()) as {
            id: number;
            direction: "in" | "out";
            path: string;
            channels: number;
            looping: boolean;
            start: number;
            format: string;
            samples: number;
        }[];
        const live = new Set<number>();
        for (const s of streams) {
            live.add(s.id);
            if (s.direction === "in") this.feed(s);
            else this.drain(s);
        }
        // A synth that was freed took its stream with it; close its recording.
        for (const [id, take] of this.recording) {
            if (live.has(id)) continue;
            this.recording.delete(id);
            this.nrt.postMessage({
                type: "record",
                ticket: id,
                path: take.path,
                samples: new Float32Array(0),
                channels: take.channels,
                sampleRate,
                format: take.format,
                final: true,
            });
        }
        for (const id of [...this.spans.keys()]) if (!live.has(id)) this.spans.delete(id);
    }

    /** One `DiskIn`: hand it what arrived, then ask for more if there is room. */
    private feed(s: {
        id: number;
        path: string;
        channels: number;
        looping: boolean;
        start: number;
        samples: number;
    }): void {
        // the first read is from the stream's start; a loop goes back to the top
        const state = this.spans.get(s.id) ?? { frame: s.start, held: null, waiting: false, ended: false };
        this.spans.set(s.id, state);
        // A stream is born not knowing its file's shape, and plays silence
        // until it does. Asking is the first thing owed it.
        if (s.channels === 0) {
            if (!state.waiting) {
                state.waiting = true;
                this.nrt!.postMessage({ type: "shape", ticket: s.id, path: s.path });
            }
            return;
        }
        if (state.held !== null) {
            const took = this.server.diskPush(s.id, state.held);
            state.held = took >= state.held.length ? null : state.held.subarray(took);
        }
        if (state.held !== null || state.waiting) return;
        if (state.ended && !s.looping) return;
        // Read ahead by whatever the ring can hold: the ring's own size is the
        // lookahead, and it is sized for about a second.
        const frames = Math.floor(s.samples / s.channels);
        if (frames < DISK_SPAN_FRAMES) return;
        state.waiting = true;
        this.nrt!.postMessage({
            type: "span",
            ticket: s.id,
            path: s.path,
            frame: state.frame,
            frames: Math.min(frames, DISK_SPAN_FRAMES * 4),
        });
    }

    /** One `DiskOut`: take what it has recorded and hand it to the Worker. */
    private drain(s: {
        id: number;
        path: string;
        format: string;
        channels: number;
        samples: number;
    }): void {
        if (!this.recording.has(s.id)) {
            this.recording.set(s.id, {
                path: s.path,
                format: s.format,
                channels: s.channels,
                waiting: false,
            });
        }
        const take = this.recording.get(s.id)!;
        if (take.waiting || s.samples < DISK_SPAN_FRAMES) return;
        const samples = this.server.diskPull(s.id, s.samples);
        if (samples.length === 0) return;
        take.waiting = true;
        this.nrt!.postMessage(
            {
                type: "record",
                ticket: s.id,
                path: s.path,
                samples,
                channels: s.channels,
                sampleRate,
                format: s.format,
                final: false,
            },
            [samples.buffer],
        );
    }

    /** What the data folders hold, read: the def store opens over it, and the
     *  packets that waited for it are served. */
    onStore(result: StoreResult): void {
        const folders = this.loading;
        this.loading = null;
        if (folders === null) return;
        try {
            if (result.error !== undefined) throw new Error(result.error);
            for (const file of result.files) this.server.holdFile(file.path, file.text ?? "");
            this.server.keepDefs(folders);
        } catch (e) {
            // the engine plays all the same, and keeps nothing
            this.port.postMessage({ type: "warning", message: `defs are not kept: ${String(e)}` });
        }
    }

    /** Hands the Worker the records that changed, if any did. */
    pumpKept(): void {
        const files = this.nrt === null ? undefined : this.server.takeKept();
        if (files === undefined) return;
        this.keeping++;
        this.nrt!.postMessage({ type: "keep", ticket: 0, files: JSON.parse(files) });
    }

    onKept(result: KeepResult): void {
        if (result.error !== undefined) {
            this.port.postMessage({ type: "warning", message: `a def is not kept: ${result.error}` });
        }
        this.keeping--;
        if (this.keeping > 0) return;
        for (const { peer, data } of this.held.splice(0)) this.reply(peer, data);
    }

    /** One reply, to the client it is for. */
    reply(peer: number, data: Uint8Array<ArrayBuffer>): void {
        (this.clients.get(peer) ?? this.port).postMessage({ type: "osc", data, peer }, [data.buffer]);
    }

    onShape(result: { ticket: number; channels?: number; error?: string }): void {
        const state = this.spans.get(result.ticket);
        if (state !== undefined) state.waiting = false;
        if (result.error !== undefined || !result.channels) {
            // Unreadable: the stream stays shapeless and silent, which is what
            // a file a native server could not open already does.
            return;
        }
        this.server.diskShape(result.ticket, result.channels);
    }

    onSpan(result: { ticket: number; samples?: Float32Array; frames?: number; error?: string }): void {
        const state = this.spans.get(result.ticket);
        if (state === undefined) return;
        state.waiting = false;
        if (result.error !== undefined || result.samples === undefined) return;
        if (result.samples.length === 0) {
            // End of file: loop back to the top, or stop asking.
            state.ended = true;
            state.frame = 0;
            return;
        }
        state.frame += result.frames ?? 0;
        const took = this.server.diskPush(result.ticket, result.samples);
        state.held = took >= result.samples.length ? null : result.samples.subarray(took);
    }

    onRecorded(result: { ticket: number; error?: string }): void {
        const take = this.recording.get(result.ticket);
        if (take !== undefined) take.waiting = false;
    }

    process(_inputs: Float32Array[][], outputs: Float32Array[][]): boolean {
        if (this.dead) return false;
        try {
            // Feed the ring in arrival order; stop at the first refusal so
            // ordering survives backpressure (retry next quantum).
            while (
                this.loading === null &&
                this.pending.length &&
                this.server.send(this.pending[0]!.peer, this.pending[0]!.bytes)
            ) {
                this.pending.shift();
            }

            const out = outputs[0] ?? [];
            const frames = out[0] ? out[0].length : 128;
            const need = frames * this.channels;
            if (this.interleaved.length !== need) {
                this.interleaved = new Float32Array(need);
            }
            this.server.process(this.interleaved);
            // The wall clock beside the block: a context that was suspended
            // (until the page's first gesture, or by the page) leaves the
            // sample counter behind it, and a timetag sent "now" would wait
            // the gap out. The rule, and when it moves, is the server's.
            if (this.server.follow_wall(Date.now() / 1000)) this.epoch = this.server.unix_epoch();
            // After the block, not before: a job leaving costs a JSON print and
            // a postMessage, and it is owed to the *next* quantum rather than
            // to this one.
            this.pumpDelegated();
            this.pumpWrite();
            this.pumpDisk();
            this.pumpFaust();
            this.pumpKept();
            for (let ch = 0; ch < out.length; ch++) {
                const dst = out[ch]!;
                if (ch >= this.channels) {
                    dst.fill(0);
                    continue;
                }
                for (let f = 0; f < frames; f++) {
                    dst[f] = this.interleaved[f * this.channels + ch]!;
                }
            }

            // poll() returns [peer u32 LE, ...packet] in one allocation; the
            // packet travels on as its own view so the main thread transfers a
            // buffer rather than copying it.
            let reply: Uint8Array | undefined;
            while ((reply = this.server.poll()) !== undefined) {
                const peer = new DataView(
                    reply.buffer,
                    reply.byteOffset,
                    4,
                ).getUint32(0, true);
                const data = reply.slice(4) as Uint8Array<ArrayBuffer>;
                if (this.keeping > 0) this.held.push({ peer, data });
                else this.reply(peer, data);
            }

            if (this.server.quit_requested()) {
                this.dead = true;
                this.broadcast({ type: "quit" });
                return false;
            }
        } catch (e) {
            this.dead = true;
            this.broadcast({ type: "error", message: String(e) });
            return false;
        }
        return true;
    }
}

registerProcessor("clausters", ClaustersProcessor);
