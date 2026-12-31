/**
 * The **audio editor**: a sound file edited as a list of parts over immutable
 * files, by the application the GUI host holds.
 *
 * The editor is one program, and it is not this one. The GUI host opens it on
 * a file ({@link GuiHost.openApp}), in a window of the host's, on an engine of
 * the application's own: what a gesture does to the take, the renders that
 * make new samples, the history, the working folder and the playback all run
 * in the host's process. This object is its **handler**: every member below
 * is one call to the application ({@link GuiHost.callApp}), and what it
 * answers is read from there each time rather than kept here. A read is
 * therefore a promise here where the reference client's is a property.
 *
 * What it opens is **a sound file**, read where it is; nothing it was handed
 * is written until it is saved. A cut takes a span out of the list, a paste
 * puts the copied spans in, and an edit that makes new samples (a pencil
 * stroke, a mix, a gain curve applied, a reverse) renders them into a file of
 * the application's working folder, which the list then names. Nothing a
 * history entry names is written again, so an undo is the list before.
 *
 * @module
 */

import type { Walk } from "../../document/history.ts";
import { Effect } from "../../document.ts";
import { readChain, writeChain } from "../../document/multitrack.ts";
import { SoundFile } from "../../soundfile.ts";
import { Segment } from "../../segments.ts";
import type { GuiHost, Stage } from "../host.ts";
import type { WindowHandle } from "../handle.ts";
import { Held, HostedEditor } from "./hosted.ts";
import type { AmplitudeUnit, RulerUnit } from "./hosted.ts";

/** The containers a part of a list reads in place. */
const STREAMED = ["wav", "w64", "rf64"];

/** Why a verb that acts on a file is refused by an editor with none open. */
const NO_FILE = "no file is open";

/**
 * Whether the audio editor reads `file` where it is: a PCM file on disk a
 * part streams from. Any other file on disk (an MP3, a FLAC) is decoded
 * into the editor's working folder when it opens, and its first save asks
 * for a path.
 */
export function readsInPlace(file: SoundFile): boolean {
    return file.path !== null && STREAMED.includes(String(file.codec));
}

/**
 * **The audio editor's transport**, as a script plays it: the verbs and the
 * span a server's `Transport` has, in the take's seconds, each one a call to
 * the application. The span is the band a drag sweeps and the loop switch is
 * `L`, so a script and a hand read and write one state. It is the editor's
 * own: another window's play never moves it.
 */
export class AudioTransport {
    private readonly editor: AudioEditor;

    constructor(editor: AudioEditor) {
        this.editor = editor;
    }

    private async state(): Promise<Record<string, any>> {
        return this.editor.query("transport");
    }

    /** Whether the take is playing. */
    async playing(): Promise<boolean> {
        return Boolean(await this.editor.act("playing"));
    }

    /** Roll, from `at` seconds when given, else from the cursor. */
    async play(at?: number): Promise<this> {
        await this.editor.act("play", at === undefined ? {} : { at: Number(at) });
        return this;
    }

    /** Hold where it is; a `play` goes on from there. */
    async pause(): Promise<this> {
        await this.editor.act("pause");
        return this;
    }

    /** Stop, and bring the file shown into focus at its cursor. */
    async stop(): Promise<this> {
        await this.editor.act("stop");
        return this;
    }

    /** Move the cursor to `at` seconds. */
    async locate(at: number): Promise<this> {
        await this.editor.act("locate", { at: Number(at) });
        return this;
    }

    /** The time range `[start, end]` in seconds, or `null`. */
    async span(): Promise<[number, number] | null> {
        const span = (await this.state()).span as [number, number] | null | undefined;
        return span === null || span === undefined ? null : [Number(span[0]), Number(span[1])];
    }

    /** Set the time range `[start, end]` in seconds, or `null` for none. */
    async setSpan(span: readonly [number, number] | null): Promise<void> {
        await this.editor.act("span", {
            show: true,
            span: span === null ? null : [Number(span[0]), Number(span[1])],
        });
    }

    /** Whether the loop switch is on: over the span, or the whole take. */
    async looping(): Promise<boolean> {
        return (await this.state()).looping === true;
    }

    /**
     * **Loop**: with `start` and `end`, set the span to them first; then turn
     * the loop on, over the span or the whole take.
     */
    async loop(start?: number, end?: number): Promise<this> {
        if (start !== undefined && end !== undefined) await this.setSpan([start, end]);
        await this.editor.act("looping", { on: true });
        return this;
    }

    /** Turn the loop off; the span stays. */
    async unloop(): Promise<this> {
        await this.editor.act("looping", { on: false });
        return this;
    }

    /**
     * Resolves when the take stops playing, or on `timeout` seconds: `true`
     * for the first, `false` for the second.
     */
    async wait(timeout?: number): Promise<boolean> {
        const deadline = timeout === undefined ? null : Date.now() + timeout * 1000;
        while (await this.playing()) {
            if (deadline !== null && Date.now() >= deadline) return false;
            await new Promise((resolve) => setTimeout(resolve, 50));
        }
        return true;
    }
}

/** **How the take is listened to** ({@link AudioEditor.listening}). */
export interface ListeningSettings {
    /** The factor it is heard at: 0 for silence, 1 as it is, up to 6 dB over it. */
    gain: number;
    /** Times as fast as it was recorded, 0.25 to 4, at the same pitch. */
    speed: number;
}

/** **The tool over the spectrogram and how a region of it is edited** ({@link AudioEditor.spectral}). */
export interface SpectralSettings {
    /** What a drag over the spectrogram is. */
    tool: "time" | "box" | "lasso" | "brush";
    /** What the brush does to what it passes over. */
    paint: "attenuate" | "boost" | "erase" | "fill";
    /** The brush's width, 2 to 200 pixels. */
    brush: number;
    /** How much an attenuation takes and a boost adds, 0 to 60 decibels. */
    db: number;
    /** The analysis an edit is made over, 256 to 16384 frames, or 0 for the spectrogram's own. */
    window: number;
}

/** **A region of the spectrum selected** ({@link AudioEditor.region}). */
export interface SpectralRegion {
    /** Where it starts, in seconds. */
    start: number;
    /** Where it ends, in seconds. */
    end: number;
    /** The bottom of its band, in hertz. */
    low: number;
    /** The top of its band, in hertz. */
    high: number;
    /** The shape inside it as rows of cells from `low` up, or `null` for the whole of it. */
    mask: boolean[][] | null;
    /**
     * What {@link AudioEditor.measureRegion} resolves to; `null` until the
     * region was rendered alone: measured, heard or copied.
     */
    statistics: RegionStatistics | null;
}

/** **What a region of the spectrum measures alone** ({@link AudioEditor.measureRegion}). */
export interface RegionStatistics {
    /**
     * One a channel an edit acts on: its `channel`, its `peak` and its `rms`,
     * both linear, and its `energy`, the integral of its square in seconds
     * (`10 * log10` of it is decibels), all over the region's own time.
     */
    channels: { channel: number; peak: number; rms: number; energy: number }[];
}

/** **How the audio editor's spectrogram analyzes and draws the take**: see {@link AudioEditor.spectrogram}. */
export interface SpectrogramSettings {
    /** The window, in frames: 256, 512, 1024, 2048 or 4096. */
    window: number;
    /** The window's shape: `"hann"`, `"hamming"`, `"blackman"`, `"sine"`, `"welch"` or `"rectangular"`. */
    shape: string;
    /** How much a window overlaps the next: 0, 0.5, 0.75, 0.875 or 0.9375, each halving the hop. */
    overlap: number;
    /** The frequency axis: `"linear"`, `"log"`, `"mel"`, `"bark"` or `"note"`. */
    scale: string;
    /** The A4 of a note axis, in hertz. */
    tuning: number;
    /** The colours: `"viridis"`, `"magma"` or `"gray"`. */
    colormap: string;
    /** The levels the colours span below their top, in decibels: 20 to 120. */
    range: number;
    /** How far the top of the colours is below full scale, in decibels: 0 to 60. */
    gain: number;
    /** Drawn smooth between the bins and the columns, rather than in blocks of measured magnitudes. */
    interpolate: boolean;
    /** Each frequency band at its own scale. */
    normalize: boolean;
}

/** How an {@link AudioEditor} opens. */
export interface AudioEditorOptions {
    /** The window's title. */
    title?: string;
    /** What the picture measures, innermost last; the application's own when not given. */
    layers?: readonly unknown[];
    /** `false` opens the take alone, with none of the application's chrome around it, the keys kept. */
    chrome?: boolean;
}

/** What a file is asked to be written in; what is left out is the take's. */
export interface FileFormat {
    /** `"float"`, `"double"`, `"int32"`, `"int24"`, `"int16"` or `"int8"`. */
    sampleFormat?: string;
    /** Its sample rate, in whole hertz. */
    sampleRate?: number;
    /** What 16 and 8 bits are rounded with: `"triangular"` or `"shaped"`. */
    dither?: string | null;
}

/** `asked` as the request says it, saying only what was given. */
function written({ sampleFormat, sampleRate, dither }: FileFormat): Record<string, unknown> {
    const said = { format: sampleFormat, sample_rate: sampleRate, dither };
    return Object.fromEntries(Object.entries(said).filter(([, value]) => value !== undefined && value !== null));
}

/**
 * **The audio editor the GUI host holds, and this script its handler.**
 *
 * `edit` over a {@link SoundFile} answers one, open. Each member is a call to
 * the application in the host's process, answered by it: a member that edits
 * resolves once the edit is made, renders and all, and one that reads asks
 * the application again each time.
 *
 * **What is marked** (`selected`, `select`, `unselect`) is the samples a drag
 * over the take covers, as a {@link Segment} over `file` (its `start` a frame
 * and its `duration` seconds), or `null`. What is marked and the transport's
 * span are one range.
 *
 * **An editor with no file open** is the application on its own:
 * `new AudioEditor()` opens one, and closing its last file leaves it so. A
 * verb that acts on a file rejects with a `RangeError` until one is added
 * (`newFile`, `openFile`).
 */
export class AudioEditor extends HostedEditor {
    /** The file it opens on, which `edit` finds an open editor by. */
    readonly opening: SoundFile | null;
    protected readonly app = "audio";
    // the window alone writes the file, so its close asks
    protected override readonly keeps = false;
    private readonly openLayers: readonly unknown[] | null;
    private readonly holders = new Held();

    constructor(file: SoundFile | null = null, { title = "Audio", layers, chrome }: AudioEditorOptions = {}) {
        super("Audio", { title, chrome });
        this.opening = file;
        this.openLayers = layers ?? null;
    }

    // ---- the window ----

    /** A sound file is read where it is, by this window alone. */
    protected heldBy(): Held {
        return this.holders;
    }

    protected openingOptions(): Record<string, unknown> {
        return this.opening !== null && this.opening.path !== null ? { path: this.opening.path } : {};
    }

    /** Nothing to hand back: the file is where it was, and the editor keeps no copy of it. */
    protected settle(): void {}

    /** Nothing to follow: every read asks the application. */
    protected async catchUp(): Promise<void> {}

    /**
     * **Ask the host to open the editor**, on `host` or the ambient one, and
     * answer its window. An editor already open answers the window it has.
     */
    override async open(host?: GuiHost, options: { stage?: Stage | null } = {}): Promise<WindowHandle> {
        const opening = this.closed;
        const window = await super.open(host, options);
        if (opening) {
            // silence not written anywhere yet: a new file of its shape
            if (this.opening !== null && this.opening.path === null) {
                const { channels, frames, sampleRate } = this.opening;
                await this.shaped(channels, frames, sampleRate);
            }
            if (this.openLayers !== null) await this.setLayers(this.openLayers);
        }
        return window;
    }

    // ---- the door ----

    /** One verb of the editor; a `RangeError` when it needs a file and none is open. */
    override async coreCall(verb: string, args: Record<string, unknown> = {}): Promise<Record<string, any>> {
        const answer = await super.coreCall(verb, args);
        if (answer.error === NO_FILE) throw new RangeError(NO_FILE);
        return answer;
    }

    private async historyVersion(): Promise<number> {
        return Number((await this.query("history")).version ?? 0);
    }

    // ---- the window's verbs ----

    /** Paste onto what is there, mixed with it: the window's `mix`. */
    mix(): Promise<boolean> { return this.verb("mix"); }

    /**
     * **Raise the selection by `db` decibels**, or lower it with a negative
     * one, rendered into a file the list then names: the window's `gain`,
     * which asks how much. The samples are 32-bit float, so what goes past
     * full scale is kept until a save in integers cuts it. Rejects with a
     * `RangeError` with nothing selected; resolves whether the take changed.
     */
    gain(db: number): Promise<boolean> { return this.editAct("gain", { db: Number(db) }); }

    /**
     * **Move the selection's level so its loudest sample is at `target`** dB,
     * full scale by default: the window's `normalize`, which asks where. Every
     * channel edited moves by the same gain, the one its loudest sample needs.
     * Rejects with a `RangeError` with nothing selected; resolves whether the
     * take changed, which a silent selection does not.
     */
    normalize(target = 0.0): Promise<boolean> { return this.editAct("normalize", { db: Number(target) }); }

    /**
     * Play the selection backwards, rendered into a file the list then
     * names: the window's `reverse`. Refused with nothing selected.
     */
    reverse(): Promise<boolean> { return this.verb("reverse"); }

    /**
     * **Swap the left and the right of a stereo take**, all of it: the
     * window's `swap_channels`. Nothing is rendered, and an undo swaps them
     * back. Rejects with a `RangeError` for a take of any other width, whose
     * channels `channelMatrix` orders; resolves whether the take changed.
     */
    swapChannels(): Promise<boolean> { return this.editAct("swap_channels"); }

    /**
     * **Make the take mono**, the average of its channels, so it never clips:
     * the window's `to_mono`. It is of the whole take, whatever is selected.
     * Rejects with a `RangeError` for a take that is mono already; resolves
     * whether the take changed.
     */
    toMono(): Promise<boolean> { return this.editAct("to_mono"); }

    /**
     * **Make each channel of the take of the ones it has**: another order,
     * fewer channels or more, up to 32. `matrix` says, for each channel of the
     * result, which one of the take it is (`[1, 0]` swaps a stereo one, `-1`
     * is silence), or a row of gains over the take's channels (`[[0.5, 0.5]]`
     * is their average). An order is not rendered; gains are. The window's
     * `channel_matrix` asks for it with a grid of ticks. Rejects with a
     * `RangeError` for a matrix that reads a channel the take does not have;
     * resolves whether the take changed.
     */
    channelMatrix(matrix: readonly number[] | readonly (readonly number[])[]): Promise<boolean> {
        const rows = [...matrix].map((row) =>
            typeof row === "number" ? Math.trunc(row) : [...row].map(Number));
        return this.editAct("channel_matrix", { matrix: rows });
    }

    /**
     * **Take the whole take to another sample rate**, in whole hertz: the same
     * sound, as long, with what the new rate cannot hold taken out rather than
     * folded back. The cursor, the selection and the markers stay at their
     * instants, and a save writes the rate it is at. The window's `resample`,
     * which asks for the rate. Rejects with a `RangeError` for no rate;
     * resolves whether the take changed.
     */
    resample(rate: number): Promise<boolean> { return this.editAct("resample", { rate: Number(rate) }); }

    /**
     * **Take the whole take's samples to another bit depth**, one of
     * {@link AudioEditor.save}'s, and make it the one a save writes: the
     * window's `convert_bit_depth`. An integer depth is heard as it will be in
     * the file; a float one keeps every sample, since the take is held in
     * 32-bit float.
     *
     * `dither` is what 16 and 8 bits are rounded with: `null`, each sample to
     * its nearest step; `"triangular"`, a noise that leaves no distortion;
     * `"shaped"`, the same noise moved to where the ear hears least. Rejects
     * with a `RangeError` for a dither with any other depth, which takes none;
     * resolves whether the take changed.
     */
    convertBitDepth(sampleFormat: string, { dither = null }: { dither?: string | null } = {}): Promise<boolean> {
        return this.editAct("convert_bit_depth", { format: String(sampleFormat), dither });
    }

    // ---- the history: the order of the file in focus ----

    /** Step the file in focus back one edit. Answers whether anything was undone. */
    override async undo(): Promise<boolean> {
        return (await this.canUndo()) && this.stepFocused("undo");
    }

    /** Step the file in focus forward again. Answers whether anything was redone. */
    override async redo(): Promise<boolean> {
        return (await this.canRedo()) && this.stepFocused("redo");
    }

    /**
     * **Goes to a state of the history of the file in focus**, in one step: the one after `state`
     * of its entries ({@link historyEntries}), `0` the one before them all. However
     * many entries are between, what is drawn and what sounds change once.
     * Whether anything moved.
     */
    override async goToState(state: number): Promise<boolean> {
        const history = await this.query("history");
        const entries = (history.entries ?? []) as string[];
        if (Math.min(state, entries.length) === history.state) return false;
        return this.stepFocused(`go_to_state:${state}`);
    }

    private async stepFocused(direction: Walk): Promise<boolean> {
        const { version } = await this.query("history");
        await this.act("event", {
            addr: "/gui_event",
            args: [this.opened().id, 0, Number(version ?? 0), direction],
        });
        return true;
    }

    // ---- the transport, and what is marked ----

    /**
     * **The take's transport**: `play`, `pause`, `stop`, `locate`, `loop`,
     * `wait` and the span, in the take's seconds.
     */
    get transport(): AudioTransport {
        return new AudioTransport(this);
    }

    /** The rate of the file in focus, in hertz. */
    async sampleRate(): Promise<number> {
        return Number((await this.coreCall("binding")).rate ?? 0);
    }

    /**
     * Where the cursor of the file in focus is, in seconds, or `null` with no
     * file open.
     */
    async cursor(): Promise<number | null> {
        const binding = await this.coreCall("binding");
        if (binding.cursor === null || binding.cursor === undefined || !binding.rate) return null;
        return Number(binding.cursor) / Number(binding.rate);
    }

    /** What is marked: a {@link Segment} over `file`, or `null`. */
    async selected(): Promise<Segment<SoundFile | null> | null> {
        const span = await this.transport.span();
        if (span === null) return null;
        const rate = await this.sampleRate();
        return new Segment(await this.file(), Math.round(span[0] * rate), span[1] - span[0]);
    }

    /**
     * Mark `marked`, a {@link Segment} (its `start` a frame, its `duration`
     * seconds); `null` marks nothing.
     */
    async select(marked: Segment<unknown> | null): Promise<void> {
        if (marked === null) return this.unselect();
        const start = Number(marked.start) / (await this.sampleRate());
        await this.transport.setSpan([start, start + Number(marked.duration)]);
    }

    /** Mark nothing. */
    async unselect(): Promise<void> {
        await this.transport.setSpan(null);
    }

    // ---- the files ----

    /**
     * **The {@link SoundFile} the take is**, at its length now: the file it
     * was opened from or last saved to, one with no path when it has not been
     * written yet, and `null` with no file open.
     */
    async file(): Promise<SoundFile | null> {
        const answer = await this.coreCall("file");
        const path = typeof answer.path === "string" ? answer.path : null;
        const frames = Number(answer.frames ?? 0);
        const channels = Number(answer.channels ?? 1);
        const rate = Number(answer.rate ?? 0);
        if (path === null) {
            return answer.untitled === true ? new SoundFile(null, frames, channels, rate) : null;
        }
        return new SoundFile(path, frames, channels, rate,
            (answer.codec as string | null) ?? null, (answer.sample_format as string | null) ?? null);
    }

    /** The open {@link SoundFile}s, in list order. */
    async files(): Promise<(SoundFile | null)[]> {
        const rows = (await this.coreCall("files")).files as { file: Record<string, any> }[];
        return rows.map(({ file: f }) =>
            f.path !== null || f.untitled
                ? new SoundFile(f.path ?? null, Number(f.frames), Number(f.channels), Number(f.rate),
                    f.codec ?? null, f.sample_format ?? null)
                : null);
    }

    /**
     * What the take is made of now: one object per span of a file, in reading
     * order: its `path`, the `start` and the `frames` of it read, and its
     * fades and shape.
     */
    async parts(): Promise<Record<string, unknown>[]> {
        return [...(((await this.coreCall("segments")).parts as Record<string, unknown>[] | undefined) ?? [])];
    }

    /**
     * **Whether the file in focus has edits its file does not hold.** A save
     * that has not completed leaves it dirty; an undo back to what was written
     * leaves it clean.
     */
    async dirty(): Promise<boolean> {
        return (await this.coreCall("binding")).dirty === true;
    }

    /**
     * **Write the take as the edits have left it**: over the file it was
     * opened from, or, given a `path`, there, which a later `save` then writes
     * over. Ctrl+S in the window is the same save. `sampleFormat` is
     * `"float"`, `"double"`, `"int32"`, `"int24"`, `"int16"` or `"int8"`; with
     * none, the depth the take was converted to
     * ({@link AudioEditor.convertBitDepth}), or `"float"`. `sampleRate` is the
     * file's, the take's when none is given, and `dither` what 16 and 8 bits
     * are rounded with: both are of the file, and the take stays as it is.
     * Resolves to the path written, once the file is whole; rejects with a
     * `RangeError` for another format, or for a dither it takes none of. With
     * no `path`, a file another program changed since it was read, or one
     * holding more than this writes, is not written over and the save rejects
     * saying why: naming the path, this one included, writes it.
     */
    async save({ path, ...asked }: { path?: string } & FileFormat = {}): Promise<string> {
        const request = written(asked);
        if (path !== undefined) request.path = this.sent(path);
        const answer = await this.act("save", { request });
        return String(answer.destination.path);
    }

    /**
     * **What the file in focus holds now, whole, and its version**:
     * `[soundFile, version]`, the take as the edits have left it written to a
     * sound file, the document left as it was -- its file, its dirty mark and
     * its history. Samples cross by disk, never by the wire: the file is what a
     * buffer reads (`Buffer.read`).
     *
     * Written at `path`, a file the take does not read, or, with none, in the
     * host's folder for reads, which lasts as long as the host does (name a
     * `path` to keep it). `sampleFormat`, `"float"` when none is given,
     * `sampleRate` and `dither` are {@link AudioEditor.save}'s. What every application's editor answers ({@link HostedEditor.read}). A path
     * in a page names its own storage.
     */
    override async read({ path, sampleFormat = "float", sampleRate, dither }: { path?: string } & FileFormat = {}): Promise<[SoundFile, number]> {
        const request = written({ sampleFormat, sampleRate, dither });
        if (path !== undefined) request.path = this.sent(path);
        const wrote = (await this.act("write", { request })).destination;
        const held = new SoundFile(
            String(wrote.path),
            Number(wrote.frames),
            Number(wrote.channels),
            Number(wrote.rate),
            null,
            String(sampleFormat),
        );
        return [held, Number(wrote.version)];
    }

    /** A take is read by {@link AudioEditor.read}, which writes it. @internal */
    protected override async readBack(): Promise<unknown> {
        return null;
    }

    /**
     * Add and focus a new file of `channels` at `rate`, as File -> New... does:
     * it has no samples until an edit puts them there, and is made and saved
     * in 32-bit float.
     */
    async newFile(channels: number, rate: number): Promise<void> {
        await this.shaped(channels, 0, rate);
    }

    /** A file not written yet, of `frames` of silence. */
    private async shaped(channels: number, frames: number, rate: number): Promise<void> {
        await this.act("newFile", {
            shape: { channels: Math.trunc(channels), frames: Math.trunc(frames), rate: Number(rate) },
        });
    }

    /**
     * Open a path or a list of paths in this editor, focusing the last.
     *
     * A file a window of the host already holds is not read again: in this
     * editor it is focused, and in another window that window comes forward
     * with it in focus.
     */
    async openFile(paths: string | readonly string[]): Promise<void> {
        await this.act("openFile", { paths: typeof paths === "string" ? this.sent(paths) : paths.map((path) => this.sent(path)) });
    }

    /** Focus the file at zero-based `index`, with its cursor and selection. */
    async focusFile(index: number): Promise<void> {
        await this.act("verb", { call: { verb: "focus_file", index: Math.trunc(index) } });
    }

    /**
     * Close the file in focus, the file at zero-based `index`, or each of
     * several: `closeFile([0, 2])`.
     */
    async closeFile(index?: number | number[]): Promise<void> {
        const at = Array.isArray(index) ? index.map(Math.trunc) : index && Math.trunc(index);
        await this.act("verb", {
            call: { verb: "close_file", ...(at === undefined ? {} : { index: at }) },
        });
    }

    /**
     * **Close every open file with nothing to save**, but the one playing: the
     * files with changes stay.
     */
    async closeUnchangedFiles(): Promise<void> {
        await this.verbWith("close_unchanged_files", {});
    }

    // ---- the inspector ----

    /**
     * **What the inspector under the file list shows of the file in focus**:
     * `name`, `path` (the file it was opened from, the compressed one a take
     * was decoded from; `null` for one never written), `container` (`"WAV"`,
     * `"MP3"`...), `sample_format`, `rate`, `channels`, `frames`, `seconds`,
     * `size` (bytes on disk; `missing` when the file is not there), `tags` (the
     * file's own fields, `[name, value]` pairs) and `statistics`: what
     * {@link analyze} measured, while the take is as it was measured, else
     * `null`. `{ empty: true }` with no file open.
     */
    async fileInfo(): Promise<Record<string, any>> {
        return { ...(await this.coreCall("file_info")) };
    }

    /**
     * **The statistics of the take as it is now**, measured -- what Process >
     * Analyze statistics and the inspector's button measure: `frames`,
     * `rate`, `channels` (per channel `min`, `max`, `peak`, `true_peak`,
     * `dc_offset` and `rms`, linear) and `loudness` (`integrated` in LUFS,
     * `range` in LU, `momentary_max` and `short_term_max`). The document is
     * left as it was: a measure is no edit. Resolves to them, and the
     * inspector shows them.
     */
    async analyze(): Promise<Record<string, any>> {
        return { ...(await this.act("analyze")).destination.statistics };
    }

    // ---- the spectrogram's settings ----

    /**
     * **How the spectrogram analyzes and draws the take**: `window` (frames:
     * 256, 512, 1024, 2048 or 4096), `shape` (the window's: `"hann"`,
     * `"hamming"`, `"blackman"`, `"sine"`, `"welch"` or `"rectangular"`),
     * `overlap` (0, windows end to end, then 0.5, 0.75, 0.875 or 0.9375, each
     * halving the hop), `scale` (`"linear"`, `"log"`, `"mel"`, `"bark"` or
     * `"note"`), `tuning` (the A4 of a note axis, in hertz), `colormap`
     * (`"viridis"`, `"magma"` or `"gray"`), `range` (the decibels the colours
     * span, 20 to 120), `gain` (how far their top is below full scale, 0 to
     * 60 dB), `interpolate` (drawn smooth rather than in blocks of measured
     * magnitudes) and `normalize` (each frequency band at its own scale). The
     * window's, whichever file is in focus; a view state, outside the history.
     */
    async spectrogram(): Promise<SpectrogramSettings> {
        return { ...((await this.coreCall("spectrogram")).spectrogram as SpectrogramSettings) };
    }

    /**
     * Change the settings named ({@link spectrogram}), the others kept. Rejects
     * with a `RangeError` naming a value none of them takes, and then nothing
     * changes.
     */
    async setSpectrogram(settings: Partial<SpectrogramSettings>): Promise<void> {
        const result = await this.view("set_spectrogram", { ...settings });
        const reason = result !== null && typeof result === "object" ? result.reason : null;
        if (reason) throw new RangeError(String(reason));
    }

    // ---- how the take is listened to ----

    /**
     * **How the take is listened to**, for the ear alone: the meter, a
     * measure, a save and a render read the take as it is. A view state,
     * outside the history, for whatever file is in focus.
     */
    async listening(): Promise<ListeningSettings> {
        return { ...((await this.coreCall("listening")).listening as ListeningSettings) };
    }

    /**
     * Change the settings named ({@link listening}), the other kept; what
     * plays goes on from where it is. Rejects with a `RangeError` naming a
     * value outside its range, and then nothing changes.
     */
    async setListening(settings: Partial<ListeningSettings>): Promise<void> {
        await this.channels("set_listening", { ...settings });
    }

    // ---- a region of the spectrum ----

    /**
     * **The tool over the spectrogram and how a region of it is edited**: a
     * view state, outside the history.
     */
    async spectral(): Promise<SpectralSettings> {
        return { ...((await this.coreCall("spectral")).spectral as SpectralSettings) };
    }

    /**
     * Change the settings named ({@link spectral}), the others kept. The verbs
     * `brush_smaller` and `brush_larger` step its width. A tool
     * over the spectrogram shows one where the window has none. Rejects with a
     * `RangeError` naming a value none of them takes, and then nothing changes.
     */
    async setSpectral(settings: Partial<SpectralSettings>): Promise<void> {
        await this.channels("set_spectral", { ...settings });
    }

    /** **The region of the spectrum selected**, or `null`. */
    async region(): Promise<SpectralRegion | null> {
        const said = (await this.coreCall("region")).region as SpectralRegion | null;
        return said === null ? null : { ...said };
    }

    /**
     * Select the band from `low` to `high` hertz (0 and the top of the
     * spectrum where they are not given) from `start` to `end` seconds, as a
     * box swept over the spectrogram does. `mask` is a shape inside it: rows of
     * cells, true or false, from `low` up, each from `start` on.
     */
    async selectRegion(
        start: number,
        end: number,
        { low = 0, high, mask }: { low?: number; high?: number; mask?: readonly (readonly boolean[])[] } = {},
    ): Promise<void> {
        await this.channels("select_region", {
            start: Number(start), end: Number(end), low: Number(low),
            high: high === undefined ? null : Number(high),
            mask: mask === undefined ? null : mask.map((row) => row.map(Boolean)),
        });
    }

    /**
     * Make the region selected `db` decibels quieter, as one undoable edit;
     * `db` and `window` are those of {@link spectral} where they are not given.
     * A stretch of time selected with no band is its whole spectrum. Resolves
     * whether the take changed.
     */
    spectralAttenuate({ db, window }: { db?: number; window?: number } = {}): Promise<boolean> {
        return this.editAct("spectral_attenuate", { db: db ?? null, window: window ?? null });
    }

    /** Make the region selected `db` decibels louder, as {@link spectralAttenuate} makes it quieter. */
    spectralBoost({ db, window }: { db?: number; window?: number } = {}): Promise<boolean> {
        return this.editAct("spectral_boost", { db: db ?? null, window: window ?? null });
    }

    /**
     * Take the region selected out of the sound, what is around it kept: what
     * Delete does over a region.
     */
    spectralErase({ window }: { window?: number } = {}): Promise<boolean> {
        return this.editAct("spectral_erase", { window: window ?? null });
    }

    /**
     * Put in the region selected what the sound around it goes on as: a click,
     * a cough or a dropout gone. A stretch longer than the window reaches is
     * refused with a `RangeError` that says how long one may be.
     */
    spectralFill({ window }: { window?: number } = {}): Promise<boolean> {
        return this.editAct("spectral_fill", { window: window ?? null });
    }

    /** Whether the region selected is heard alone as the take plays. */
    async hearingRegion(): Promise<boolean> {
        return Boolean((await this.coreCall("hearing_region")).on);
    }

    /**
     * **Hear the region selected alone** as the take plays, the rest of it
     * silent, or the take as it is; the other way with no argument. While it
     * is on, every region selected is rendered alone as it is selected, and
     * this resolves once the one selected now is. The document is left as it
     * was. Rejects with a `RangeError` with no region selected.
     */
    async hearRegion(on?: boolean): Promise<void> {
        await this.channels("hear_region", { on: on ?? null });
    }

    /**
     * **What the region selected measures alone**, the rest of the sound taken
     * away. The document is left as it was: a measure is no edit. Rejects with
     * a `RangeError` with no region selected.
     */
    async measureRegion(): Promise<RegionStatistics> {
        return { ...(await this.act("measureRegion")).destination.statistics };
    }

    /**
     * Retry failed repairs of this editor's files without repeating edits.
     * Call after resolving the I/O failure; rejects with a `CommandError` if
     * repair fails again. Does nothing if none remain.
     */
    async retryPending(): Promise<void> {
        await this.act("retry");
    }

    // ---- what the picture shows ----

    /**
     * Visual layers, back to front. Two different domains cannot share the
     * vertical axis; use `y: "box"` for the overlaid amplitude layer.
     */
    async layers(): Promise<unknown[]> {
        return [...(((await this.coreCall("binding")).layers as unknown[] | undefined) ?? [])];
    }

    /** Set the visual layers ({@link AudioEditor.layers}). */
    async setLayers(stack: string | Iterable<unknown>): Promise<void> {
        await this.view("layers", { stack: typeof stack === "string" ? stack : [...stack] });
    }

    private async view(verb: string, args: Record<string, unknown> = {}): Promise<any> {
        return this.act("verb", { call: { verb, version: await this.historyVersion(), ...args } });
    }

    /** The active edit body, separate from the take's visual layers. */
    async layer(): Promise<string> {
        return String((await this.coreCall("layer")).layer);
    }

    /** Put the edit body `name` in hand. */
    async setLayer(name: string): Promise<void> {
        await this.view("layer", { name });
    }

    /** Show a visual layer, appending it if absent. */
    async showLayer(name: string): Promise<void> { await this.view("show_layer", { name }); }

    /** Hide a visual layer, keeping its place and settings. */
    async hideLayer(name: string): Promise<void> { await this.view("hide_layer", { name }); }

    /** Toggle a layer's solo; only visible soloed layers are drawn. */
    async soloLayer(name: string): Promise<void> { await this.view("solo_layer", { name }); }

    /** Set a layer's opacity between zero and one. */
    async layerAlpha(name: string, alpha: number): Promise<void> {
        await this.view("layer_alpha", { name, alpha });
    }

    /** Show the peak and RMS waveform in the take's lane. */
    async viewWave(): Promise<void> { await this.view("view_wave"); }

    /** Show the spectrogram in the take's lane. */
    async viewSpectrogram(): Promise<void> { await this.view("view_spectrogram"); }

    /**
     * **What the window's time ruler counts in**: `"beats"` (bars and beats,
     * through the tempo map), `"time"` (minutes and seconds), `"samples"`, or a
     * timecode at a standard frame rate, `"timecode_"` and its rate
     * (`"timecode_25"`, `"timecode_29_97_drop"`; `timecode` writes one)
     * -- the View menu's Ruler, the window's own and no edit. A take's ruler is under it, seconds until another is
     * chosen; a take has no tempo, so `"beats"` is refused with why.
     */
    async ruler(): Promise<string> {
        return this.rulerUnit();
    }

    /** Sets what the window's time ruler counts in: no edit. */
    setRuler(unit: RulerUnit): Promise<void> {
        return this.chooseRuler(unit);
    }

    /**
     * **What the value ruler beside a waveform counts in**: `"norm"` (a
     * fraction of full scale, until another is chosen), `"percent"`, `"db"`
     * (decibels below full scale) or `"bits"` (sample values, at the file's
     * bit depth) -- the View menu's Amplitude ruler and the ruler's own menu,
     * the window's own and no edit. What it counts beside a spectrogram is the
     * `scale` of `setSpectrogram`.
     */
    async amplitudeRuler(): Promise<string> {
        return this.chosen("amplitude_");
    }

    /** Sets what the value ruler beside a waveform counts in: no edit. */
    setAmplitudeRuler(unit: AmplitudeUnit): Promise<void> {
        return this.choose("amplitude_", unit);
    }

    /**
     * **How the window's views follow the playing cursor**: `"off"` (they
     * stay where they were left), `"page"` (a page at a time, turned when the
     * cursor reaches the view's end) or `"continuous"` (the cursor still at
     * the middle, the views moving under it). It is the View menu's Follow,
     * the window's own and no edit, `"off"` until another is chosen. The host
     * moves the views from the transport, so no message crosses a frame; a
     * hand down on them while they play holds them until it lets go, and
     * nothing else does: a zoom keeps the play cursor where it stands.
     */
    async follow(): Promise<string> {
        return this.followMode();
    }

    /** Sets how the window's views follow the playing cursor: no edit. */
    setFollow(mode: "off" | "page" | "continuous"): Promise<void> {
        return this.chooseFollow(mode);
    }

    /**
     * Show both, stacked: the waveform in the take's lane and the spectrogram
     * in a lane under it, on one time axis.
     */
    async viewBoth(): Promise<void> { await this.view("view_both"); }

    /**
     * Show the next of the three views, round them: the waveform, the
     * spectrogram, both. The toolbar's button, whose icon is the one shown.
     */
    async nextView(): Promise<void> { await this.view("next_view"); }

    /**
     * Draw the RMS level inside the waveform's peaks, or not; the other way
     * with `on` left out. Kept for the waveform's next view while only the
     * spectrogram shows.
     */
    async viewRms(on?: boolean): Promise<void> {
        await this.view("view_rms", on === undefined ? {} : { on: Boolean(on) });
    }

    /** The channels drawn folded, in order. A view state, outside the history. */
    async folded(): Promise<number[]> {
        return [...((await this.coreCall("folded")).folded as number[])];
    }

    /** Fold channel `channel` (from 0) to a strip, or unfold it. */
    async foldChannel(channel: number): Promise<void> {
        await this.channels("fold_channel", { channel: Math.trunc(channel) });
    }

    /** Show channel `channel` alone: every other channel folded. */
    async soloChannel(channel: number): Promise<void> {
        await this.channels("solo_channel", { channel: Math.trunc(channel) });
    }

    /** Unfold every channel. */
    async showAllChannels(): Promise<void> {
        await this.channels("show_all_channels");
    }

    /**
     * **The channels an edit acts on**, in order: every one of them until
     * some are chosen ({@link editChannels}), by the Edit menu's Edit channel
     * or by a click on a channel's ruler. A view state, outside the history.
     */
    async editedChannels(): Promise<number[]> {
        return [...((await this.coreCall("edited_channels")).channels as number[])];
    }

    /**
     * Choose the channels an edit acts on, indices from 0; every one without
     * `channels`. What is copied is as wide as they are; a cut or a delete
     * leaves silence in them, and a paste goes over what they hold, so the
     * take keeps its length and the others are untouched.
     */
    async editChannels(channels: readonly number[] = []): Promise<void> {
        await this.channels("edit_channels", { channels: channels.map(Math.trunc) });
    }

    private async channels(verb: string, args: Record<string, unknown> = {}): Promise<void> {
        const result = await this.view(verb, args);
        const reason = result !== null && typeof result === "object" ? result.reason : null;
        if (reason) throw new RangeError(String(reason));
    }

    // ---- the markers ----

    /**
     * **The instants the take names**: `[seconds, name, color]` triples in
     * the order of their times, `name` `null` for one with none and `color`
     * (`"#rrggbb"`) `null` for one its place on the ruler colours. They are
     * the ones its time ruler shows, which a hand puts down with Ctrl+click
     * there and edits with a double click on one, and a save writes into its
     * file as cue points, which keep no colour. A cut takes the ones inside
     * it and pulls the rest in; a paste pushes them out.
     */
    async markers(): Promise<[number, string | null, string | null][]> {
        const said = (await this.coreCall("markers")).markers as [number, string | null, string | null][];
        return said.map(([at, name, color]) => [Number(at), name ?? null, color ?? null]);
    }

    /** Set the take's markers, `[seconds, name, color]` triples or
     *  `[seconds, name]` pairs in any order, as one undoable edit. Resolves
     *  whether they changed. */
    setMarkers(markers: Iterable<readonly [number, string | null, (string | null)?]>): Promise<boolean> {
        const said = [...markers].map(([at, name, color]) => [
            Number(at),
            name === null ? null : String(name),
            color === undefined || color === null ? null : String(color),
        ]);
        return this.editAct("setmarkers", { markers: said });
    }

    // ---- the gain envelope ----

    /**
     * Gain envelope as time/value/shape/curve quads, with time in seconds. One
     * is unity. Editing the curve is non-destructive; `applyEnvelope` renders
     * it into a new take, and while its panel is shown it is heard as the
     * take plays (`hearProcess`).
     */
    async envelope(): Promise<number[]> {
        return [...((await this.coreCall("envelope")).points as number[])];
    }

    /** Set gain quads as one undoable edit. Times never decrease; two points at one time are a jump. */
    setEnvelope(points: Iterable<number>): Promise<boolean> {
        return this.editAct("setautomation", { points: [...points].map(Number) });
    }

    /**
     * Show and select the gain curve over the take, and its panel beside
     * it, as the process in hand (`inHand`); `verb("envelope")` puts both
     * away.
     */
    async showEnvelope(): Promise<void> {
        await this.view("show_envelope");
    }

    /** Render gain into a new take and reset the curve to unity, in one undo step. */
    applyEnvelope(): Promise<boolean> {
        return this.editAct("apply_envelope");
    }

    /**
     * **`processes` rendered over the selection**, refused with nothing
     * selected (`selectAll`), into a file the list then names: a list of effects
     * (`Effect`, or def names), rendered offline as a multitrack's region
     * renders its processes. The list becomes the one the processes' panel
     * shows; with none, the panel's list is rendered. One undo step. Rejects
     * with a `RangeError` naming a def the engine does not hold.
     */
    process(processes?: Iterable<Effect | string>): Promise<boolean> {
        if (processes === undefined) return this.editAct("process");
        const listed = [...processes].map((p) => (p instanceof Effect ? p : new Effect(String(p))));
        return this.editAct("process", { processes: writeChain(listed) });
    }

    // ---- the process in hand ----

    /**
     * **The process in hand**, by its panel's name: `"gain_envelope"` or
     * `"processes"`, whichever is shown, or `null`. One is in hand at a time:
     * showing one's panel puts the other's away.
     */
    async inHand(): Promise<string | null> {
        return (await this.coreCall("in_hand")).process as string | null;
    }

    /** **The list of effects of the processes' panel.** */
    async processes(): Promise<Effect[]> {
        return readChain((await this.coreCall("in_hand")).processes);
    }

    /**
     * Put another list of effects in the processes' panel, which changes
     * nothing in the take: it is heard as the take plays while the panel is
     * shown (`hearProcess`), and `apply` renders it.
     */
    async setProcesses(effects: Iterable<Effect | string>): Promise<void> {
        const listed = [...effects].map((p) => (p instanceof Effect ? p : new Effect(String(p))));
        await this.editAct("set_processes", { processes: writeChain(listed) });
    }

    /**
     * **The presets of the def** `defName`, by name: the ones kept in the
     * data folder, then a plugin's own programs.
     */
    async presets(defName: string): Promise<string[]> {
        return [...((await this.query("presets")).presets[defName] ?? [])];
    }

    /**
     * **Keep what an effect of `processes` is set to as the preset** `name`
     * of its def, `effect` its id in the list: every control's value and a
     * plugin's own state, in the data folder, where every window finds it. One
     * of that name is replaced.
     */
    async savePreset(effect: number, name: string): Promise<void> {
        await this.editAct("save_preset", { effect, preset: name });
    }

    /**
     * **Set an effect of `processes` to the preset** `name` of its def
     * (`presets`), one kept or a program of its plugin. Throws a `RangeError`
     * for a name its def does not have.
     */
    async loadPreset(effect: number, name: string): Promise<void> {
        await this.editAct("load_preset", { effect, preset: name });
    }

    /** Whether the process in hand is heard as the take plays. */
    async hearing(): Promise<boolean> {
        return Boolean((await this.coreCall("in_hand")).hearing);
    }

    /**
     * Hear the process in hand on the take as it plays, or the take as it
     * is; the other way with no argument. A process is heard from the moment
     * its panel is shown, and nothing is written; a list of effects over the
     * selection alone, which is what `apply` renders. Applied, it is heard
     * again once another span is selected. Rejects with none in hand.
     */
    async hearProcess(on?: boolean): Promise<void> {
        await this.editAct("hear_process", { on: on ?? null });
    }

    /**
     * **Render the process in hand into the take**, in one undo step: the
     * gain curve over the whole take, or the list of effects over the
     * selection. A take that plays is stopped first. Rejects with none in
     * hand, or nothing to apply.
     */
    apply(): Promise<boolean> {
        return this.editAct("apply");
    }

    /**
     * The process in hand as it starts: a flat gain curve, or an empty list
     * of effects. Its panel stays.
     */
    resetProcess(): Promise<boolean> {
        return this.editAct("reset_process");
    }

    /** The process in hand reset (`resetProcess`) and put away. */
    cancelProcess(): Promise<boolean> {
        return this.editAct("cancel_process");
    }

    // ---- what a hand does to the take ----

    /**
     * **A stroke through `points`**, each a `[frame, value]` pair in the order
     * drawn, on `channel`: what Alt and a drag draw on the take. Between two
     * points the samples are the straight line from one to the next, as a
     * hand's stroke writes them, and the stroke is rendered into a file the
     * list then names over the frames it covers. One undo step. Rejects with a
     * `RangeError` for a stroke outside the take.
     */
    draw(points: Iterable<readonly [number, number]>, channel = 0): Promise<boolean> {
        const drawn = [...points].map(([frame, value]) => [Math.round(Number(frame)), Number(value)]);
        return this.editAct("draw", { channel: Math.trunc(channel), points: drawn });
    }

    /**
     * **Sample `frame` of `channel` set to `value`**: what Ctrl and a drag do
     * to a sample, a stroke of one. One undo step.
     */
    moveSample(frame: number, value: number, channel = 0): Promise<boolean> {
        return this.editAct("sample", { channel: Math.trunc(channel), frame: Math.round(Number(frame)), value: Number(value) });
    }

    /**
     * **A span of a file put in at frame `at`**, as a paste of it puts one
     * in: `segment` is a {@link Segment} over a {@link SoundFile} that is
     * written somewhere (its `start` a frame of the file, its `duration`
     * seconds), and what was at `at` and after it comes later. The take reads
     * the file where it is and no sample is carried; samples a script made go
     * in through a file it wrote. One undo step. Rejects with a `RangeError`
     * for a span past the end of its file, or a file with no path.
     */
    insert(segment: Segment<SoundFile>, at: number): Promise<boolean> {
        const file = segment.source;
        if (!(file instanceof SoundFile) || file.path === null) {
            return Promise.reject(new RangeError("a part reads a file: write the samples to one first"));
        }
        const part = {
            path: this.sent(file.path),
            start: Math.round(Number(segment.start)),
            frames: Math.round(Number(segment.duration) * file.sampleRate),
            source_channels: file.channels,
            source_frames: file.frames,
            source_rate: file.sampleRate,
        };
        return this.editAct("insert", { part, at: Math.round(Number(at)) });
    }

    private async editAct(verb: string, args: Record<string, unknown> = {}): Promise<boolean> {
        const result = ((await this.act("act", { call: { verb, ...args } })) ?? {}) as Record<string, any>;
        if (result.reason) throw new RangeError(String(result.reason));
        return result.changed === true;
    }
}
