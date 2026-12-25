// Buffers, with client-side index allocation.
//
// The server's buffer pool is a finite boot-time resource (`--max-buffers`),
// indices allocated by the client (like scsynth). A `Buffer` holds an index
// and the server it lives on, and owns the `/buffer_*` commands addressed to it:
// `Buffer.alloc`, `Buffer.read` and `Buffer.load` create one, and `gen`,
// `zero`, `info`, `getSamples`, `setSamples` and `free` drive it.
//
// The handle keeps the `BufferInfo` the server last reported and reads its
// shape off it: a buffer only changes when a command of yours changes it, so
// unlike a node's record this one stays true (`clausters/defs/info.py`).
//
// The allocator is a registry (the core's occupancy map): a freed slot is
// always reusable, a double free is refused loudly, exhaustion throws instead
// of wrapping. The `Server` sizes it from its options (`maxBuffers`).

import { AllocationError, CommandError } from "../errors.ts";
import { IdSpaces, requireCore } from "../base/core.ts";
import { blobToSamples, samplesToBlob } from "../base/bulk.ts";
import { sentPath } from "../base/files.ts";
import { fetchSoundfile } from "../data/samples.ts";
import type { MsgArg } from "../base/osc.ts";
import { parseBufferList } from "./info.ts";
import type { BufferInfo } from "./info.ts";
import type { Server } from "./server/index.ts";
import { resolveServer } from "./wire.ts";
import { SoundFile } from "../soundfile.ts";
import type { SoundFileFormat } from "../soundfile.ts";

export const NUM_BUFFERS = 4096;

/** The path a read command names: a path, or a {@link SoundFile}'s. */
function filePath(file: string | SoundFile): string {
    const path = typeof file === "string" ? file : file.path;
    if (path === null) {
        throw new RangeError(
            "this sound file is not written anywhere yet, so there is nothing to read; "
                + "SoundFile.toBuffer allocates its shape",
        );
    }
    return path;
}

/** What every `Buffer` constructor takes: which server, and how long to wait. */
export interface BufferOptions {
    /** How long to wait for the server's `/done`; the handle's by default. */
    timeout?: number;
    /** The server to allocate on; the ambient session's by default. */
    server?: Server;
}

/**
 * A block of samples the server holds, and a synth reads or writes.
 *
 * Where a `Bus` is a patch point that forgets everything each block, a buffer
 * **stays**: it is memory on the server, addressed by a slot number, that
 * outlives every node touching it. That makes it the one place a session keeps
 * something with random access -- a sound file to play back or granulate, a
 * wavetable an oscillator scans, a delay line, an impulse response, a recording
 * being written while it plays.
 *
 * A buffer is not itself audible. Something has to read it: the `playBuf` UGen
 * for straight playback, `bufRd` for reading at an index you compute (a phasor,
 * a granulator's random offsets), `vosc`/`shaper` for wavetables,
 * `diskIn`/`diskOut` to stream past what fits in memory. So a buffer usually
 * reaches your ears the same way anything else does -- through a `Synth` whose
 * def names its `bufnum`.
 *
 * **Allocation is asynchronous, and that is the thing to get right.** The server
 * does the work on a worker thread and answers `/done`, so `alloc` and `read`
 * resolve on that reply by default; sequenced offline (NRT) they are scored at
 * time 0 instead, so the renderer has the samples before time advances. Either
 * way the buffer is ready when the promise resolves. Pass `wait: false` only when
 * you are going to sequence the barrier yourself with `Server.sync`.
 *
 * The shape (`frames`, `channels`, `sampleRate`) is cached, because unlike a
 * node's state a buffer only changes shape when you change it. `info` refreshes
 * it from the server.
 *
 * A sound file read in, played back, and its samples pulled to the client:
 *
 * ```ts
 * import { Buffer, Server, Synth, SynthDef } from "clausters";
 * import { control, out, playBuf } from "clausters/defs";
 *
 * const s = await new Server().boot();
 * const d = new SynthDef("player",
 *     out(0, playBuf(control("bufnum", 0.0), 0.0, control("rate", 1.0)).mul(0.5)));
 * await d.send(s);
 *
 * const b = await Buffer.read("sample.wav", { server: s });  // resolves on /done
 * console.log(b.frames, b.channels, b.sampleRate);           // the shape, already known
 *
 * const n = new Synth("player", { bufnum: b.bufnum }, { server: s });
 *
 * const head = await b.getSamples({ start: 0, count: 64 });  // the first 64, client-side
 * await b.setSamples(head.map((v) => v * 0.5));              // edited, and written back
 * n.free();
 * b.free();                                                   // the slot returns to the pool
 * ```
 */
export class Buffer {
    /**
     * What the server holds under this slot, as last read from it -- a
     * buffer's shape only changes by a command of yours, so unlike a node's
     * record this one can be kept. `info` refreshes it; `frames`, `channels`
     * and `sampleRate` read it.
     */
    private record: BufferInfo;
    /**
     * The server this buffer lives on (set by `alloc`, `read` and `load`), so
     * its commands know where to go without being told.
     */
    readonly server?: Server;
    /**
     * The **file these samples came from**, when they came from one -- `read` and
     * `readChannels` set it, `alloc` leaves it `null`. It is carried and never
     * acted on: nothing re-reads it behind your back. What it is for is saying
     * where the samples are when a session is written down, which is exactly what
     * a session's source table needs and the one thing a bare slot number cannot
     * tell it.
     */
    path: string | null = null;

    constructor(
        bufnum: number,
        frames = 0,
        channels = 1,
        sampleRate = 0.0,
        server?: Server,
    ) {
        this.record = { bufnum, frames, channels, sampleRate, exists: true };
        this.server = server;
    }

    /** The slot this buffer occupies in the server's pool. */
    get bufnum(): number {
        return this.record.bufnum;
    }

    /** Frames per channel, 0 while unknown (see `info`). */
    get frames(): number {
        return this.record.frames;
    }

    /** Channels per frame. */
    get channels(): number {
        return this.record.channels;
    }

    /** The server's rate for this buffer, 0 while unknown (see `info`). */
    get sampleRate(): number {
        return this.record.sampleRate;
    }

    // ---- constructors ----

    /**
     * Allocates a zeroed buffer (`/buffer_alloc`).
     *
     * `sampleRate` is the rate the samples will be written at, `0` (the
     * default) for the server's: a buffer filled with frames of a take
     * recorded at another rate holds samples at that rate, and every reader
     * takes the rate off the buffer.
     */
    static async alloc(
        frames: number,
        channels = 1,
        {
            sampleRate = 0.0,
            wait = true,
            timeout,
            server: on,
        }: BufferOptions & { sampleRate?: number; wait?: boolean } = {},
    ): Promise<Buffer> {
        const server = resolveServer(on);
        const bufnum = server.buffers.alloc();
        const args: MsgArg[] = [
            ["i", bufnum],
            ["i", Math.trunc(frames)],
            ["i", Math.trunc(channels)],
            ...(sampleRate > 0 ? [["f", sampleRate] as MsgArg] : []),
        ];
        if (!wait) {
            server.sendMsg("/buffer_alloc", ...args);
            return new Buffer(bufnum, frames, channels, sampleRate, server);
        }
        try {
            await server.command("/buffer_alloc", args, timeout);
        } catch (error) {
            server.buffers.free(bufnum);
            throw error;
        }
        return new Buffer(bufnum, frames, channels, sampleRate, server);
    }

    /**
     * Loads a sound file into a freshly allocated buffer (`/buffer_allocRead`).
     *
     * **The path is whichever filesystem the server has.** Over the WebSocket
     * carrier that is a native server's disk. In a tab it is the page's own
     * storage (`opfs`), `/`-separated under the origin's root -- the read leaves
     * the AudioWorklet for the NRT worker, which decodes it with the server's
     * own decoder, so the samples are the ones a native read of the same file
     * gives. `load` is the other door and a different thing: a file over the
     * network, decoded by the browser.
     *
     * `file` is a path or a {@link SoundFile}; one not written yet has nothing
     * to read ({@link SoundFile.toBuffer} allocates it). A relative one is this
     * program's, under node, wherever a server on this machine was started, and
     * the buffer's `path` is the absolute one. On another machine, and in an
     * offline score, it goes as typed.
     */
    static async read(
        file: string | SoundFile,
        {
            fileStart = 0,
            numFrames = 0,
            timeout,
            server: on,
        }: BufferOptions & { fileStart?: number; numFrames?: number } = {},
    ): Promise<Buffer> {
        const named = filePath(file);
        const server = resolveServer(on);
        const path = sentPath(named, server.connection);
        const bufnum = server.buffers.alloc();
        try {
            await server.command(
                "/buffer_allocRead",
                [["i", bufnum], path, ["i", fileStart], ["i", numFrames]],
                timeout,
            );
        } catch (error) {
            server.buffers.free(bufnum);
            throw error;
        }
        // The shape is the file's, so the client cannot know it in advance:
        // read it back, and the returned handle carries it.
        const buffer = new Buffer(bufnum, 0, 1, 0.0, server);
        buffer.path = path;
        await buffer.info(timeout);
        return buffer;
    }

    /**
     * Loads **selected channels** of a sound file into a freshly allocated
     * buffer (`/buffer_allocReadChannel`) -- how one channel of a stereo file
     * lands in a mono buffer, which {@link read} cannot do (it takes the file
     * whole).
     *
     * `channels` names the channel indices to keep, in the order given: `[1]`
     * is the right channel alone, `[1, 0]` swaps a pair, `[0, 0]` makes a mono
     * file two-channel. A channel the file does not have throws rather than
     * reading as silence. The shape comes from the file *and* the selection.
     * `file` is a path or a {@link SoundFile}.
     */
    static async readChannels(
        file: string | SoundFile,
        channels: number[],
        {
            fileStart = 0,
            numFrames = 0,
            timeout,
            server: on,
        }: BufferOptions & { fileStart?: number; numFrames?: number } = {},
    ): Promise<Buffer> {
        const named = filePath(file);
        const server = resolveServer(on);
        const path = sentPath(named, server.connection);
        const bufnum = server.buffers.alloc();
        try {
            await server.command(
                "/buffer_allocReadChannel",
                [
                    ["i", bufnum],
                    path,
                    ["i", fileStart],
                    ["i", numFrames],
                    ...channels.map((c): MsgArg => ["i", Math.trunc(c)]),
                ],
                timeout,
            );
        } catch (error) {
            server.buffers.free(bufnum);
            throw error;
        }
        const buffer = new Buffer(bufnum, 0, 1, 0.0, server);
        buffer.path = path;
        await buffer.info(timeout);
        return buffer;
    }

    /**
     * Loads an audio file at `url` into a freshly allocated buffer -- a file
     * reached over the **network**, which is the half `read` cannot do.
     *
     * `read` takes a path, of the page's own storage in a tab, and this takes a
     * URL; both decode with the server's own decoder, so the samples are the
     * ones a native read of the same file gives, at the file's own rate.
     *
     * `fetch` and that decoder produce the samples, which the carrier installs
     * directly -- it shares memory with the engine. The returned handle
     * carries the decoded shape, so a view can lay out its axis before reading
     * a sample.
     *
     * **In-page only**, now by cost rather than by impossibility: a socket
     * carrier would have to push every decoded sample over the wire in
     * `setSamples` chunks, where the server can read the file itself in one
     * command. Over a `--ws` server, load it server-side with `read`
     * (`/buffer_allocRead`).
     */
    static async load(
        url: string,
        { timeout, server: on }: BufferOptions = {},
    ): Promise<Buffer> {
        const server = resolveServer(on);
        const bulkLoad = server.connection.bulkLoad;
        if (!bulkLoad) {
            throw new CommandError(
                "Buffer.load needs a carrier that shares memory with the server " +
                    "(the in-page engine); over a socket use Buffer.read, which " +
                    "loads the file on the server",
            );
        }
        const { samples, channels, frames, sampleRate } = await fetchSoundfile(url);
        const buffer = await Buffer.alloc(frames, channels, { timeout, server });
        await bulkLoad.call(
            server.connection,
            buffer.bufnum,
            channels,
            sampleRate,
            samples,
        );
        return new Buffer(buffer.bufnum, frames, channels, sampleRate, server);
    }

    /**
     * Installs interleaved `samples` into a freshly allocated buffer -- a take
     * that exists **in this program** rather than in a file.
     *
     * `read` is the other direction and is the one to use when there is a file
     * the server can open itself; this is for samples the client holds -- a
     * render read back, an edit computed here, a table built in the page. It
     * is what closes the loop the `render` verb opens, and in a tab it is the
     * *only* way back from a render to something that sounds: a page has
     * neither a file to write nor a filesystem the server could read one from.
     *
     * The same call exists in the Python client (`Buffer.from_samples`) and
     * means the same thing. What differs is only how fast the samples travel:
     * over the in-page engine they are one copy into shared memory, and over a
     * socket they go as `setSamples`' blob runs, which every carrier has.
     *
     * **The array you pass is yours afterwards**, on either carrier. The
     * in-page path posts the samples to the worklet with their buffer in the
     * transfer list, which would leave your `Float32Array` detached -- reading
     * it again throws, and a view taken of it earlier silently goes empty --
     * so what travels is a copy this call makes. That is one copy of the take
     * on this thread, and the alternative was a call that empties its argument
     * on one carrier and not the other.
     */
    static async fromSamples(
        samples: Float32Array,
        channels = 1,
        sampleRate = 0.0,
        { timeout, server: on }: BufferOptions = {},
    ): Promise<Buffer> {
        const server = resolveServer(on);
        const rate = sampleRate > 0
            ? sampleRate
            : (await server.queryInfo(timeout)).nominalSampleRate;
        const frames = Math.floor(samples.length / Math.max(1, channels));
        const buffer = await Buffer.alloc(frames, channels, { timeout, server });
        const bulkLoad = server.connection.bulkLoad;
        if (bulkLoad) {
            // `.slice()` and not `samples`: the carrier consumes what it is
            // given (see `Connection.bulkLoad`), and what it is given here
            // belongs to the caller.
            await bulkLoad.call(
                server.connection,
                buffer.bufnum,
                channels,
                rate,
                samples.slice(),
            );
        } else {
            // The carrier shares no memory with the server, so the samples go
            // the way every other bulk write goes: blob runs, chunked and
            // closed by one barrier. Slower, never unavailable -- the reference
            // client has only this path and the call means the same there.
            await buffer.setSamples(samples, { timeout });
        }
        return new Buffer(buffer.bufnum, frames, channels, rate, server);
    }

    // ---- the commands addressed to this buffer ----

    /**
     * Fills this buffer through `/buffer_gen` (the wavetable/generator commands:
     * `"env"`, `"sine1"`/`"sine2"`/`"sine3"`, `"cheby"`, `"copy"`, and
     * `"prepare_partconv"` with `fftSize, irBufnum` -- the partitioned-kernel
     * preparation the `conv` UGen reads; size the target with
     * `partconvFrames`, and give it an impulse response at the server's
     * sample rate -- the server converts no rates).
     *
     * `args` follow each command's own shape -- the wavetable generators take
     * an integer flag word first, then their values. They are tagged by the
     * same rule as `sendMsg` (an integral number is an int32), so a flag
     * word arrives as the int the server requires.
     */
    async gen(
        cmd: string,
        args: MsgArg[] = [],
        { wait = true, timeout }: { wait?: boolean; timeout?: number } = {},
    ): Promise<void> {
        const payload: MsgArg[] = [["i", this.bufnum], cmd, ...args];
        if (!wait) {
            this.srv().sendMsg("/buffer_gen", ...payload);
            return;
        }
        await this.srv().command("/buffer_gen", payload, timeout);
    }

    /**
     * Reads a sound file into this buffer (`/buffer_read`), keeping its shape --
     * the in-place counterpart of `Buffer.read`, which allocates one to fit the
     * file.
     *
     * The path is the server's, as in `read` -- a native server's disk over the
     * WebSocket carrier, the page's own storage (`opfs`) in a tab. `file` is a
     * path or a {@link SoundFile}.
     *
     * **Not yet delegated in a tab**, unlike `read`: this one overlays the
     * file onto the buffer's current contents, which live in the engine's own
     * memory, so the job cannot leave without shipping them out and back. It
     * is named in `clients/web/PLAN.md` rather than left to be found by ear.
     */
    async readInto(
        file: string | SoundFile,
        {
            fileStart = 0,
            numFrames = -1,
            bufStart = 0,
            wait = true,
            timeout,
        }: {
            fileStart?: number;
            numFrames?: number;
            bufStart?: number;
            wait?: boolean;
            timeout?: number;
        } = {},
    ): Promise<void> {
        const path = sentPath(filePath(file), this.srv().connection);
        const args: MsgArg[] = [
            ["i", this.bufnum],
            path,
            ["i", fileStart],
            ["i", numFrames],
            ["i", bufStart],
        ];
        if (!wait) {
            this.srv().sendMsg("/buffer_read", ...args);
            return;
        }
        await this.srv().command("/buffer_read", args, timeout);
    }

    /**
     * Writes this buffer to a WAV file on the **server's** filesystem
     * (`/buffer_write`); `sampleFormat` is `"int16"`, `"int8"`,
     * `"int24"`, `"int32"`, `"float"` or `"double"`.
     *
     * Server-side, so it reaches a native server over the WebSocket carrier.
     * A page saving what it has read itself downloads a blob instead -- the
     * samples are already there (`getSamples`).
     */
    async write(
        path: string,
        {
            sampleFormat = "int16",
            numFrames = -1,
            bufStart = 0,
            wait = true,
            timeout,
        }: {
            sampleFormat?: SoundFileFormat;
            numFrames?: number;
            bufStart?: number;
            wait?: boolean;
            timeout?: number;
        } = {},
    ): Promise<SoundFile | null> {
        path = sentPath(path, this.srv().connection);
        const args: MsgArg[] = [
            ["i", this.bufnum],
            path,
            "wav",
            sampleFormat,
            ["i", numFrames],
            ["i", bufStart],
        ];
        if (!wait) {
            this.srv().sendMsg("/buffer_write", ...args);
            return null;
        }
        await this.srv().command("/buffer_write", args, timeout);
        if (!(this.frames && this.channels)) return null;
        const start = Math.min(Math.max(0, Math.trunc(bufStart)), this.frames);
        const frames = numFrames < 0 ? this.frames - start : Math.min(Math.trunc(numFrames), this.frames - start);
        return new SoundFile(path, frames, this.channels, this.sampleRate, "wav", sampleFormat);
    }

    /** Zeroes this buffer (`/buffer_zero`). */
    async zero({
        wait = true,
        timeout,
    }: { wait?: boolean; timeout?: number } = {}): Promise<void> {
        const args: MsgArg[] = [["i", this.bufnum]];
        if (!wait) {
            this.srv().sendMsg("/buffer_zero", ...args);
            return;
        }
        await this.srv().command("/buffer_zero", args, timeout);
    }

    /**
     * Maps this buffer out of the shared segment (`/buffer_attach`).
     *
     * Only meaningful against a server that **attached** to a segment somebody
     * else owns -- the RT server of an editor's setup, which holds the
     * devices and plays samples the on-demand session owns. It maps every
     * buffer the owner had published when it started, so this is for one
     * published since.
     *
     * A page never owns shared samples itself (a browser cannot map a file),
     * so this is a command a page **sends** to a native server, not a door
     * into one: the samples still reach a page through `/buffer_getRange`.
     */
    async attach({
        wait = true,
        timeout,
    }: { wait?: boolean; timeout?: number } = {}): Promise<void> {
        const args: MsgArg[] = [["i", this.bufnum]];
        if (!wait) {
            this.srv().sendMsg("/buffer_attach", ...args);
            return;
        }
        await this.srv().command("/buffer_attach", args, timeout);
    }

    /**
     * Announces that a span of this buffer was written (`/buffer_touch`).
     *
     * For a local peer that edited the samples **in place**, through the
     * shared segment, where a write reaches no wire at all. The span, not the
     * samples: the server broadcasts `/buffer_touched bufnum channel start
     * frames` to every `/server_notify` client but the one that wrote.
     *
     * A page never writes that way -- a browser cannot map a file -- so this is
     * here as the **listening** end's counterpart: a page holding a picture of
     * a take that a native editor is editing hears `/buffer_touched` and
     * re-reads that span with {@link getSamples}.
     *
     * There is no reply: it is a notification, not a command.
     */
    touch(channel: number, start: number, frames: number): void {
        this.srv().sendMsg(
            "/buffer_touch",
            ["i", this.bufnum],
            ["i", channel],
            ["i", start],
            ["i", frames],
        );
    }

    /**
     * The shared body of a write: fire, or await `/done`.
     *
     * Writes are async, and they **compose in flight** -- the server chains a
     * batch of writes on one buffer, so several `wait: false` writes in a row
     * each build on the last rather than each on the contents you started
     * with.
     */
    private async edit(
        addr: string,
        rest: MsgArg[],
        wait: boolean,
        timeout?: number,
    ): Promise<void> {
        const args: MsgArg[] = [["i", this.bufnum], ...rest];
        if (!wait) {
            this.srv().sendMsg(addr, ...args);
            return;
        }
        await this.srv().command(addr, args, timeout);
    }

    /**
     * Writes runs of one repeated value (`/buffer_fill`), each a
     * `[start, count, value]` triple.
     *
     * Indices are **flat and interleaved**, like {@link setSamples}'s. Several
     * runs ride in one message, and a run past the end throws rather than being
     * clamped.
     */
    async fill(
        runs: [number, number, number][],
        { wait = true, timeout }: { wait?: boolean; timeout?: number } = {},
    ): Promise<void> {
        const rest: MsgArg[] = [];
        for (const [start, count, value] of runs) {
            rest.push(["i", Math.trunc(start)], ["i", Math.trunc(count)], ["f", value]);
        }
        await this.edit("/buffer_fill", rest, wait, timeout);
    }

    /**
     * **Edits a region of the buffer's spectrum**, in place and in every
     * channel (`/buffer_spectral`): `frames` frames from `start` (to the end
     * by default), between `low` and `high` hertz (up to the top with none).
     *
     * `edit` is `"gain"`, the region's level changed by `db` decibels;
     * `"erase"`, what stands out of the background there taken away; `"fill"`,
     * its contents replaced by what goes on around it; or `"isolate"`, the
     * region left alone and the rest of the buffer silent, which with the
     * region 60 dB down is the sound again. `window` is the size of the
     * analysis, a power of two from 256 to 16384: a longer one tells closer
     * partials apart and a shorter one follows faster events. Nothing further
     * than a window from the region changes, but for a region isolated.
     *
     * `mask` is a shape inside that box: rows of columns, the first row at
     * `low` and the first column at `start`, each cell true where the region
     * is.
     *
     * A fill makes a second of sound in some seconds of the server's time, and
     * is of 512 columns at most (a quarter of a `window` each).
     */
    async spectral(
        edit: "gain" | "erase" | "fill" | "isolate",
        start = 0,
        frames = -1,
        {
            low = 0,
            high,
            db = 0,
            window = 2048,
            mask,
            wait = true,
            timeout,
        }: {
            low?: number;
            high?: number;
            db?: number;
            window?: number;
            mask?: readonly (readonly (boolean | number)[])[];
            wait?: boolean;
            timeout?: number;
        } = {},
    ): Promise<void> {
        const args: MsgArg[] = [
            ["s", edit], ["i", Math.trunc(start)], ["i", Math.trunc(frames)],
            ["f", low], ["f", high ?? 1e9], ["f", db], ["i", Math.trunc(window)],
        ];
        if (mask !== undefined) {
            const cols = Math.max(0, ...mask.map((row) => row.length));
            const bits = new Uint8Array(Math.ceil((mask.length * cols) / 8));
            mask.forEach((row, r) => {
                row.forEach((inside, c) => {
                    const at = r * cols + c;
                    if (inside) bits[at >> 3] |= 1 << (at % 8);
                });
            });
            args.push(["i", cols], ["i", mask.length], ["b", bits]);
        }
        await this.edit("/buffer_spectral", args, wait, timeout);
    }

    /**
     * Reads selected channels of a sound file into **this** buffer
     * (`/buffer_readChannel`), keeping its shape -- so the selection must have
     * as many channels as the buffer does. {@link readChannels} is the form
     * that allocates for you. `file` is a path or a {@link SoundFile}.
     */
    async readChannelsInto(
        file: string | SoundFile,
        channels: number[],
        {
            fileStart = 0,
            numFrames = -1,
            bufStart = 0,
            wait = true,
            timeout,
        }: {
            fileStart?: number;
            numFrames?: number;
            bufStart?: number;
            wait?: boolean;
            timeout?: number;
        } = {},
    ): Promise<void> {
        const path = sentPath(filePath(file), this.srv().connection);
        await this.edit(
            "/buffer_readChannel",
            [
                path,
                ["i", fileStart],
                ["i", numFrames],
                ["i", bufStart],
                ...channels.map((c): MsgArg => ["i", Math.trunc(c)]),
            ],
            wait,
            timeout,
        );
    }

    /**
     * Asks the running server what it holds in this slot (`/buffer_query` ->
     * `/buffer_query.reply bufnum frames channels sampleRate`), keeps the record on the
     * handle and returns it.
     *
     * Unlike a node's, a buffer's record is worth keeping: its shape changes
     * only by a command of yours, so what this reads stays true until you
     * change it. A slot with nothing in it (never allocated, or freed) comes
     * back with `exists` false rather than throwing.
     */
    async info(timeout?: number): Promise<BufferInfo> {
        const msg = await this.srv().request("/buffer_query", [["i", this.bufnum]], {
            expect: ["/buffer_query.reply"],
            timeout,
        });
        this.record = parseBufferList(msg.args)[0]!;
        return this.record;
    }

    /**
     * Reads interleaved samples out of this buffer (`/buffer_getRange` -> `/buffer_getRange.reply`), in
     * chunks, as one `Float32Array`. `count` -1 reads to the end (the shape is
     * queried first). Sample indices are flat across channels
     * (`frame * channels + channel`), so a stereo buffer reads `L R L R ...`.
     *
     * `chunk` (samples per round trip) defaults to the carrier's own bound
     * (`Server.bulkChunk`) -- megabytes per reply on a stream carrier, the
     * classic 1024 where one delivery bounds the reply (a datagram, the page's
     * ring). This is the bulk path behind a waveform view: feed the
     * result to `Peaks.build` for the summary the picture is drawn from (a
     * `waveform` widget over this buffer has the host walk the same path).
     *
     * `setSamples` is the way back, so an editor view can read, edit and write.
     */
    async getSamples({
        start = 0,
        count = -1,
        chunk,
        timeout,
    }: { start?: number; count?: number; chunk?: number; timeout?: number } = {}):
        Promise<Float32Array> {
        const server = this.srv();
        const step = chunk ?? (await server.bulkChunk(timeout));
        let total = count;
        if (total < 0) {
            const shape = await this.info(timeout);
            total = Math.max(0, shape.frames * shape.channels - start);
        }
        const out = new Float32Array(total);
        let got = 0;
        while (got < total) {
            const n = Math.min(step, total - got);
            const msg = await server.request(
                "/buffer_getRange",
                [["i", this.bufnum], ["i", start + got], ["i", n]],
                { expect: ["/buffer_getRange.reply"], timeout },
            );
            // /buffer_getRange.reply: bufnum, start, blob -- the samples arrive
            // as bytes and are unpacked in one native call, never per sample.
            const run = blobToSamples(msg.args[2] as Uint8Array);
            if (run.length === 0) break; // past the end: the server has no more
            out.set(run.subarray(0, Math.min(run.length, total - got)), got);
            got += run.length;
        }
        return got === total ? out : out.subarray(0, got);
    }

    /**
     * Writes interleaved samples into this buffer (`/buffer_setRange`), in
     * chunks -- the write half of `getSamples`, and the step that closes an
     * editor's read -> edit -> write cycle.
     *
     * `samples` is laid down from flat index `start`, so a stereo buffer is
     * written interleaved `L R L R ...`, exactly as it reads back. The samples
     * cross as one little-endian `f32` blob per chunk rather than as float
     * arguments -- the protocol's rule for bulk data, and what makes writing a
     * multi-megabyte edit a byte copy instead of a per-sample encode. The buffer
     * must already exist and keeps its shape: writing past its end rejects
     * rather than being clamped, since a short write would lose samples the
     * caller believes it stored.
     *
     * The shape comes from the server's mirror, so a write immediately after
     * `alloc` needs that alloc to have completed -- which awaiting it already
     * guarantees. `chunk` sizes each round trip and defaults to the
     * transport's bound, exactly as in `getSamples`.
     */
    async setSamples(
        samples: ArrayLike<number>,
        {
            start = 0,
            chunk,
            wait = true,
            timeout,
        }: { start?: number; chunk?: number; wait?: boolean; timeout?: number } = {},
    ): Promise<void> {
        await this.setRuns("/buffer_setRange", samples, start, chunk, wait, timeout, []);
    }

    /**
     * Writes consecutive frames of **one channel** (`/buffer_setRangeChannel`).
     *
     * The channel form of {@link setSamples}, and the one an editor needs:
     * storage is interleaved, so a channel's frames are `channels` apart and no
     * flat start and length name one. Here `start` and the run are frames *of
     * that channel*, so drawing over the left channel of a stereo take is one
     * message and leaves the right one untouched. A run past the end rejects,
     * reported in frames -- the unit it was written in -- and a channel the
     * buffer does not have rejects too.
     */
    async setChannelSamples(
        channel: number,
        samples: ArrayLike<number>,
        {
            start = 0,
            chunk,
            wait = true,
            timeout,
        }: { start?: number; chunk?: number; wait?: boolean; timeout?: number } = {},
    ): Promise<void> {
        await this.setRuns(
            "/buffer_setRangeChannel",
            samples,
            start,
            chunk,
            wait,
            timeout,
            [["i", channel]],
        );
    }

    /**
     * The chunked blob write both write-a-run methods send, differing only in
     * the address and in what stands before the run (nothing, or the channel).
     * The positions are in the address' own unit -- flat samples, or frames of
     * one channel -- and the chunking is the same arithmetic either way.
     */
    private async setRuns(
        addr: string,
        samples: ArrayLike<number>,
        start: number,
        chunk: number | undefined,
        wait: boolean,
        timeout: number | undefined,
        head: MsgArg[],
    ): Promise<void> {
        if (samples.length === 0) return;
        const server = this.srv();
        const step = chunk ?? (await server.bulkChunk(timeout));
        const floats = samples instanceof Float32Array
            ? samples
            : Float32Array.from(samples as ArrayLike<number>);
        for (let at = 0; at < floats.length; at += step) {
            // One native pack per chunk: the samples cross as bytes, so nothing
            // here or in the OSC encoder touches them one at a time.
            server.sendMsg(
                addr,
                ["i", this.bufnum],
                ...head,
                ["i", start + at],
                samplesToBlob(floats.subarray(at, at + step)),
            );
        }
        // One barrier for the whole batch rather than a /done per chunk: the
        // queue completes them in order anyway, so awaiting per chunk would
        // cost a round trip per chunk -- time proportional to the edit's
        // *length* instead of its size.
        if (wait) await server.barrier(timeout);
    }

    /**
     * Writes one sample by flat index (`/buffer_set`) -- the single-sample
     * counterpart of `setSamples`, for a touch-up that does not deserve a run.
     */
    async setSample(
        index: number,
        value: number,
        { wait = true, timeout }: { wait?: boolean; timeout?: number } = {},
    ): Promise<void> {
        const args: MsgArg[] = [["i", this.bufnum], ["i", index], ["f", value]];
        if (!wait) {
            this.srv().sendMsg("/buffer_set", ...args);
            return;
        }
        await this.srv().command("/buffer_set", args, timeout);
    }

    /**
     * Writes one frame of one channel (`/buffer_setChannel`) -- the
     * single-sample counterpart of {@link setChannelSamples}, addressed by
     * frame rather than by flat index.
     */
    async setChannelSample(
        channel: number,
        frame: number,
        value: number,
        { wait = true, timeout }: { wait?: boolean; timeout?: number } = {},
    ): Promise<void> {
        const args: MsgArg[] = [
            ["i", this.bufnum],
            ["i", channel],
            ["i", frame],
            ["f", value],
        ];
        if (!wait) {
            this.srv().sendMsg("/buffer_setChannel", ...args);
            return;
        }
        await this.srv().command("/buffer_setChannel", args, timeout);
    }

    /** Frees this buffer on the server and returns its index to the pool. */
    free(): void {
        const server = this.srv();
        server.sendMsg("/buffer_free", ["i", this.bufnum]);
        server.buffers.free(this.bufnum);
    }

    /** This buffer's server, or a clear failure when the handle carries none. */
    private srv(): Server {
        if (!this.server) {
            throw new Error(
                `buffer ${this.bufnum} has no server: build the handle with one, ` +
                    `e.g. new Buffer(${this.bufnum}, 0, 1, 0, server)`,
            );
        }
        return this.server;
    }
}

/** Anything a command can address by buffer number: a handle or the number. */
export type BufferLike = Buffer | number;

/** The index behind a buffer handle or a bare number. */
export function bufferNumber(buf: BufferLike): number {
    return typeof buf === "number" ? buf : buf.bufnum;
}

/** The buffer-slot space of a client's {@link IdSpaces}. */
export class BufferAllocator {
    private readonly spaces: IdSpaces;

    /** The buffer-slot space of a client's {@link IdSpaces}. */
    constructor(spaces: IdSpaces) {
        requireCore("a buffer allocator");
        this.spaces = spaces;
    }

    /** A free buffer index; throws when the pool is exhausted. */
    alloc(): number {
        try {
            return this.spaces.alloc("buffers", 1);
        } catch {
            throw new AllocationError("out of buffer slots");
        }
    }

    /**
     * Returns `bufnum` to the pool. A double free (or an index this
     * allocator never handed out) throws -- a lost buffer slot is a client
     * bug, never absorbed silently.
     */
    free(bufnum: number): void {
        try {
            this.spaces.release("buffers", bufnum, 1);
        } catch {
            throw new AllocationError(`double free of buffer ${bufnum}: not currently allocated`);
        }
    }

    /** How many buffer slots are currently allocated. */
    get inUse(): number {
        return this.spaces.inUse("buffers");
    }
}
