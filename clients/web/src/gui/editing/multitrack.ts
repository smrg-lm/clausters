/**
 * The **multitrack**: its tracks read from their files and played by the
 * application the GUI host holds, and this page its handler.
 *
 * The multitrack is one program, and it is not this one. The GUI host opens
 * it ({@link GuiHost.openApp}) in a window of the host's, on an engine of the
 * application's own: over a saved multitrack, whose takes are read where they
 * are -- their headers when it opens, their samples as the transport reads
 * them, their peaks, kept in the multitrack's `peaks/` folder, as the window
 * draws them -- or over a {@link Multitrack} handed to it whole, an
 * **untitled multitrack** with no file behind it until it is saved. What a
 * gesture does, the history, the playback and the save all run in the host's
 * process. Every member below is one call to the application
 * ({@link GuiHost.callApp}), and what it answers is read from there each time
 * rather than kept here. A read is therefore a promise here where the
 * reference client's is a property.
 *
 * **The page's multitrack is the window's while it is open.** A change made
 * through the {@link Multitrack} it was opened over -- the file's, or the
 * one handed over -- is an edit of the window's, undone by its Ctrl+Z, in the
 * order the page made them, and `multitrack.history` is the window's
 * history. When the window goes, the multitrack holds what the window left
 * it as. **The multitrack's objects answer at once from a copy this page
 * holds**, since a call to the host is a promise: the copy is brought to the
 * window's after each of the page's own changes and steps, and after what a
 * hand does in the window, which the host tells the page
 * (`/gui_app_changed`). The reference client reads the window's at every
 * read.
 *
 * A box of notes plays the sequence the multitrack holds for it, and a double
 * click on one opens its roll in the same application, one history with the
 * multitrack.
 *
 * @module
 */

import { Automation, CurveRegion, Effect, Multitrack, Region, Section, Snapshot as MixSnapshot, TakeLane, Track } from "../../document.ts";
import { writeChain } from "../../document/multitrack.ts";
import { MultitrackFile } from "./multitrack-file.ts";
import type { Extra } from "../../document/format.ts";
import type { WindowHistory, WindowOver } from "../../document/multitrack.ts";
import type { GuiHost } from "../host.ts";
import { EventSequence } from "../../seq/sequence.ts";
import { NotesEditor } from "./events.ts";
import { Held, HostedEditor, MultitrackTransport } from "./hosted.ts";
import type { RulerUnit } from "./hosted.ts";
import { Counting, counting } from "./counting.ts";
import { Marking, marking } from "./marking.ts";

export { MultitrackTransport };

/** How a {@link MultitrackEditor} opens. */
export interface MultitrackEditorOptions {
    /** The window's title; the file's name when not given, `"Untitled"` for a multitrack. */
    title?: string;
    /**
     * `false` opens the multitrack alone, with none of the application's
     * chrome around it (its transport row kept under it), the keys kept.
     */
    chrome?: boolean;
}

/** A multitrack as a window hands it back, and as `/gui_app_open` takes it again: its contents, its file, its last save. */
interface Snapshot {
    file: Extra;
    path: string | null;
    saved: Extra | null;
}

/**
 * **What a window left each multitrack as**, by the multitrack, so that
 * opening it again, from this handler or from a later `edit`, reads none of
 * it from the file over changes the window left behind.
 */
const snapshots = new WeakMap<Multitrack, Snapshot>();

/** **Which regions a verb over regions acts on**: the boxes held, unless named. */
export interface RegionVerbOptions {
    /** The regions to act on, instead of the boxes held. */
    regions?: Iterable<Region>;
}

/**
 * **The multitrack the GUI host holds, and this page its handler.**
 *
 * `edit` over a `MultitrackFile` that has a file, or over a
 * {@link Multitrack}, answers one, open. Each member is a call to the
 * application in the host's process, answered by it. A multitrack with no file
 * is refused with a `RangeError`: save it first.
 *
 * **What is marked** (`selected`, `select`, `unselect`) is the boxes the hand
 * holds -- a click, Ctrl+click, Shift+click or a marquee -- as the {@link Region} objects of
 * the multitrack, in the order the boxes are drawn. The window's, not the
 * multitrack's: it enters no history, and nothing is marked with no window
 * open. (The time range a sweep leaves is the transport's.)
 */
export class MultitrackEditor extends HostedEditor implements WindowOver {
    /** Whether a hand has changed the data since this was last cleared. */
    dirty = false;

    protected override changedByHand(): void {
        this.dirty = true;
    }

    /** The file it was opened over, or `null` for an untitled one. */
    readonly file: MultitrackFile | null;
    /** The multitrack it was opened over: the window's while it is open, `null` for one opened over nothing. */
    readonly multitrack: Multitrack | null;
    protected readonly app = "multitrack";
    private filed: string | null;
    private snapshot: Snapshot | null = null;
    private readonly holders = new Held();

    constructor(
        structure: MultitrackFile | Multitrack | null = null,
        { title, chrome }: MultitrackEditorOptions = {},
    ) {
        if (structure !== null && !(structure instanceof Multitrack)
            && (structure.path === null || structure.path === undefined)) {
            throw new RangeError(
                "the multitrack editor opens a file, and this one has " +
                    "none: save it first (`file.save(path)`)",
            );
        }
        const filed = structure === null || structure instanceof Multitrack ? null : String(structure.path);
        const fallback = structure === null ? "Multitrack"
            : filed === null ? "Untitled" : filed.split("/").pop()!;
        super(fallback, { title, chrome });
        this.filed = filed;
        if (structure === null) {
            this.file = null;
            this.multitrack = null;
            return;
        }
        if (structure instanceof Multitrack) {
            this.file = null;
            this.multitrack = structure;
        } else {
            this.file = structure;
            this.multitrack = structure.multitrack;
        }
        // what a window left this multitrack as, if one did: it is opened over that
        this.snapshot = snapshots.get(this.multitrack) ?? null;
        if (this.snapshot !== null) this.filed = this.snapshot.path;
    }

    // ---- the window ----

    protected heldBy(): Held {
        return this.holders;
    }

    /** Opened again after its window went, it is opened over what that window left it as (the module's documentation). */
    protected openingOptions(): Record<string, unknown> {
        if (this.snapshot !== null && this.multitrack !== null) {
            return { snapshot: { ...this.snapshot, file: { ...this.snapshot.file, multitrack: this.multitrack.write() } } };
        }
        if (this.filed !== null) return { path: this.filed };
        if (this.multitrack !== null) return { multitrack: this.multitrack.write() };
        return {};
    }

    /** The page's multitrack is the window's from now on. */
    protected taken(): void {
        if (this.multitrack !== null) this.multitrack.window = this;
    }

    /**
     * Hand the page's multitrack back, once the window is done with it: what
     * the window left it as, and the file it was opened over brought to
     * the same. A window that let go hands its snapshot over as `left`; one
     * that closed, the multitrack, with the snapshot beside it.
     */
    protected settle(given: Record<string, unknown> | null): void {
        const host = this.host as GuiHost;
        const id = this.opened().id;
        let snapshot: Snapshot | null;
        let left: unknown;
        if (this.released) {
            snapshot = given as Snapshot | null;
            left = host.closedWith(id);
        } else {
            snapshot = host.closedSnapshot(id) as Snapshot | null;
            left = given;
        }
        const multitrack = this.multitrack;
        if (multitrack === null || multitrack.window !== this) return;
        multitrack.window = null;
        if (snapshot !== null) left = snapshot.file.multitrack ?? left;
        if (left !== null && typeof left === "object") multitrack.holdWritten(left as Extra);
        if (snapshot === null) return;
        snapshots.set(multitrack, snapshot);
        this.snapshot = snapshot;
        this.filed = snapshot.path;
        if (this.file !== null) {
            Object.assign(this.file, MultitrackFile.read(snapshot.file), { multitrack, path: snapshot.path });
        }
    }

    /** Brings the copy the page holds to the window's, when no change of the page's is still waiting. */
    protected async catchUp(): Promise<void> {
        if (this.multitrack === null) return;
        const state = await this.asked("handle", { call: { verb: "state" } });
        if (this.pending === 0 && state !== null && typeof state === "object") this.multitrack?.holdWritten(state as Extra);
    }

    protected override async readBack(held: Record<string, unknown>): Promise<unknown> {
        const written = held.multitrack;
        return written !== null && typeof written === "object" ? Multitrack.read(written as Extra) : null;
    }

    /** The file it opened, or `null` for an untitled one. */
    get path(): string | null {
        return this.filed;
    }

    // ---- the door ----

    /**
     * A change the page's multitrack made, with its answer, whose `current`
     * is the edit that puts it back: an edit of the window's under `label`,
     * sent after the ones before it -- or, inside an
     * {@link WindowHistory.entry}, kept for the entry's end. `version` is the one the page's copy is at after it: the
     * window applies the same edit by the same function, so where it answers
     * that version too the copy is right and is not read again.
     *
     * @internal
     */
    forward(intent: Extra, label: string, { current, version }: { current?: unknown; version?: number }): void {
        const alike = (answer: Extra | null) => answer?.applied === true && answer.version === version;
        if (this.legs !== null) {
            this.legs.push({ forward: intent, backward: current });
            this.send("handle", { call: { verb: "apply", intent }, label, record: false }, alike);
            return;
        }
        this.send("handle", { call: { verb: "apply", intent }, label }, alike);
    }

    // ---- the window's verbs ----

    /** Split the box under the cursor: the window's `split`. */
    split(): Promise<boolean> {
        return this.verb("split");
    }

    /** Join the selected boxes: the window's `join`. */
    join(): Promise<boolean> {
        return this.verb("join");
    }

    /** Move the selected boxes onto the grid: the window's `quantize`. */
    quantize(): Promise<boolean> {
        return this.verb("quantize");
    }

    /** Switch whether a pass stops where the contents end: the window's `stop_at_end`. */
    stopAtEnd(): Promise<boolean> {
        return this.verb("stop_at_end");
    }

    /**
     * Turn the metronome on or off: a click on every beat of the meter while
     * the transport rolls, a higher one where a bar starts -- the window's
     * `metronome` (K). It goes straight to the device, so no meter shows it
     * and no render has it.
     */
    metronome(): Promise<boolean> {
        return this.verb("metronome");
    }

    /**
     * **Record on the tracks armed** ({@link MultitrackEditor.arm}), or end the
     * recording under way: the window's `record` (Ctrl+R). Each armed track
     * writes the device inputs it names into a file beside the multitrack's,
     * which lands as a region where it was played: what the device takes to be
     * heard and to be read is taken off. A multitrack that was never saved has
     * nowhere to record into and is refused. A track of notes writes
     * what is played at the MIDI input instead, and a box of notes lands.
     *
     * While the transport rolls it begins there and the pass rolls on. Over a
     * loop each pass is a take lane of its own, the last one played, and with a
     * punch ({@link MultitrackEditor.punch}) what is kept is that span. Landing
     * is one edit.
     */
    record(): Promise<boolean> {
        return this.verb("record");
    }

    /** **Whether a recording is being written**. */
    async recording(): Promise<boolean> {
        return (await this.coreCall("recording")).recording === true;
    }

    /**
     * **Arm** `track` for the next recording, or let it go; the other state
     * when `on` is not given. With no `track`, the tracks held: the window's
     * `arm` (Alt+A). The window's state, so no edit; a track that plays a
     * bus, a folder, and one frozen or record safe is not armed, which
     * {@link MultitrackEditor.armed} says.
     */
    async arm(track?: Track, on?: boolean): Promise<void> {
        await this.timelineVerb("arm", { track: track?.ident, on });
    }

    /** **The tracks armed for recording**, as the {@link Track} of each, in the multitrack's order. */
    async armed(): Promise<Track[]> {
        const ids = new Set(((await this.coreCall("recording")).armed as number[] | undefined) ?? []);
        if (this.multitrack === null) return [];
        return [...this.multitrack.tracks].filter((t) => ids.has(t.ident));
    }

    /**
     * **Count `bars` bars before a recording begins**, the multitrack waiting
     * at its place; `0` counts none, and with nothing given it is turned on or
     * off. The window's `count_in`.
     */
    async countIn(bars?: number): Promise<void> {
        await this.timelineVerb("count_in", { bars });
    }

    /**
     * **Play `bars` bars before the place a recording begins at**; `0` plays
     * none, and with nothing given it is turned on or off. The window's
     * `pre_roll`.
     */
    async preRoll(bars?: number): Promise<void> {
        await this.timelineVerb("pre_roll", { bars });
    }

    /**
     * **Keep what is recorded from `start` to `end`**, in seconds, and nothing
     * outside it. With neither, over the time range selected, or the punch
     * there is taken away: the window's `punch`. One edit; on the structure,
     * {@link Multitrack.punch}.
     */
    punch(start?: number, end?: number): Promise<boolean> {
        return this.timelineVerb("punch", { start, end });
    }

    /** Give every track its default height back: the window's `reset_heights`. */
    resetHeights(): Promise<boolean> {
        return this.verb("reset_heights");
    }

    /** Draw every track as low as its header can be used: the window's `compact_tracks`. */
    compactTracks(): Promise<boolean> {
        return this.verb("compact_tracks");
    }

    /** Draw every box of samples as its take's waveform, as the audio editor draws a take: the window's `view_wave`. */
    viewWave(): Promise<boolean> {
        return this.verb("view_wave");
    }

    /** Draw every box of samples as its take's spectrogram, as the audio editor draws a take: the window's `view_spectrogram`. */
    viewSpectrogram(): Promise<boolean> {
        return this.verb("view_spectrogram");
    }

    // ---- the grid ----

    /** One verb of the window's editor (`grid`, `sync`), and its answer. */
    private async editorVerb(call: Record<string, unknown>): Promise<Record<string, any>> {
        return ((await this.act("verb", { call })) ?? {}) as Record<string, any>;
    }

    /** The grid a box snaps to and `quantize` moves it onto, in beats. */
    async grid(): Promise<number> {
        return Number((await this.editorVerb({ verb: "grid" })).grid ?? 0);
    }

    /** Sets the grid, in beats. */
    async setGrid(beats: number): Promise<void> {
        await this.editorVerb({ verb: "sync", grid: Number(beats) });
    }

    /** Whether a box the hand moves snaps to the grid. */
    async snapToGrid(): Promise<boolean> {
        return Boolean((await this.editorVerb({ verb: "grid" })).snap);
    }

    /** Sets whether a box the hand moves snaps to the grid. */
    async setSnapToGrid(on: boolean): Promise<void> {
        await this.editorVerb({ verb: "sync", snap: Boolean(on) });
    }

    /**
     * **Whether a box the hand moves goes by whole grid steps** from where it
     * was, keeping how far off a line it sat, rather than onto a line: the
     * View menu's `grid_relative`, the window's own.
     */
    async gridRelative(): Promise<boolean> {
        return Boolean((await this.editorVerb({ verb: "grid" })).relative);
    }

    /** Sets whether a box moves by whole grid steps. */
    async setGridRelative(on: boolean): Promise<void> {
        if (Boolean(on) !== (await this.gridRelative())) {
            await this.verb("grid_relative");
        }
    }

    /**
     * **What the tracks' headers show** after the name, in the order they are
     * laid out: `"gain"`, `"mute"`, `"solo"`, `"automation"`, `"effects"`,
     * `"arm"`, `"monitor"`, `"pan"`, `"width"`, `"lanes"` and `"meter"`. Where a header
     * is too narrow for all of them, the last are not drawn. The View menu's Track Headers, the
     * window's own.
     */
    async headerControls(): Promise<string[]> {
        return [...((await this.editorVerb({ verb: "grid" })).headers ?? [])];
    }

    /** Sets what the tracks' headers show, by name. */
    async setHeaderControls(names: string[]): Promise<void> {
        const shown = await this.headerControls();
        const turned = [
            ...shown.filter((name) => !names.includes(name)),
            ...names.filter((name) => !shown.includes(name)),
        ];
        for (const name of [...new Set(turned)].sort()) {
            await this.verb(`header_${name}`);
        }
    }

    /**
     * **Delete the time range swept on the ruler**, over every track,
     * closing the gap on each, and on the curves and the markers too while
     * the ripple is `"all"`. The window's `delete_time`.
     */
    deleteTime(): Promise<boolean> {
        return this.verb("delete_time");
    }

    /** **Insert as much time as the range swept on the ruler**, at its start, over every track: the window's `insert_time`. */
    insertTime(): Promise<boolean> {
        return this.verb("insert_time");
    }

    /** **Crop to the range swept on the ruler**, over every track: the window's `crop`. */
    crop(): Promise<boolean> {
        return this.verb("crop");
    }

    // ---- the verbs over regions ----

    /**
     * **One verb over regions**, as the window's menu entry would do it over
     * the boxes held, or over `regions` when named, with the numbers the
     * window would otherwise ask or read off what it shows. Answers whether
     * anything changed.
     */
    private regionVerb(
        verb: string,
        regions?: Iterable<Region>,
        numbers: Record<string, unknown> = {},
    ): Promise<boolean> {
        return this.verbWith(verb, {
            ...numbers,
            regions: regions === undefined ? undefined : [...regions].map((r) => r.ident),
        });
    }

    /** **How far a nudge and a slip move**, in seconds; `0` is one step of the grid where the regions are, the default. The window's own. */
    async nudgeValue(): Promise<number> {
        return Number((await this.editorVerb({ verb: "grid" })).nudge ?? 0);
    }

    /** Sets the nudge value, in seconds; `0` is one step of the grid. */
    async setNudgeValue(seconds: number): Promise<void> {
        await this.editorVerb({ verb: "sync", nudge: Number(seconds) });
    }

    /**
     * **Move the regions** by `by` seconds (signed), or by the nudge value,
     * later or `earlier`: the window's `nudge_later` and `nudge_earlier`
     * (Alt+Right, Alt+Left). A group moves whole and a region whose position
     * is locked stays.
     */
    nudge(by?: number, { earlier = false, regions }: RegionVerbOptions & { earlier?: boolean } = {}): Promise<boolean> {
        if (by !== undefined) return this.regionVerb("nudge", regions, { at: Number(by) });
        return this.regionVerb(earlier ? "nudge_earlier" : "nudge_later", regions);
    }

    /** **Put the regions' start at** `at` seconds, or at the position cursor, keeping how they lie to one another: the window's `spot`. */
    spot(at?: number, { regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("spot", regions, { at });
    }

    /** **Put each region back where its source was recorded**, by the source's time stamp: the window's `spot_stamp`. */
    spotStamp({ regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("spot_stamp", regions);
    }

    /** **A copy of the regions right after them**: the window's `duplicate` (Ctrl+D). */
    duplicate({ regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("duplicate", regions);
    }

    /** **`times` copies of the regions, one after another**, independent or `linked` to them: the window's `repeat`. */
    repeat(times = 1, { linked = false, regions }: RegionVerbOptions & { linked?: boolean } = {}): Promise<boolean> {
        return this.regionVerb("repeat", regions, { times: Math.trunc(times), linked: Boolean(linked) });
    }

    /** **Copies of the regions up to the end of the time range**: the window's `fill`. */
    fill({ regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("fill", regions);
    }

    /** **Mute the regions, or unmute them** if all are muted: the window's `mute_regions` (M). */
    muteRegions({ regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("mute_regions", regions);
    }

    /** **Lock the regions'** `"position"`, `"length"` or `"all"`: the window's `lock_position`, `lock_length` and `lock_all`. */
    lock(what: "position" | "length" | "all" = "all", { regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb(`lock_${what}`, regions);
    }

    /** **Unlock the regions**: the window's `unlock`. */
    unlock({ regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("unlock", regions);
    }

    /** **Trim the regions to the time range**: the window's `trim_to_range`. */
    trimToRange({ regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("trim_to_range", regions);
    }

    /** **Trim the regions' start to** `at`, or to the position cursor: the window's `trim_start`. */
    trimStart(at?: number, { regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("trim_start", regions, { at });
    }

    /** **Trim the regions' end to** `at`, or to the position cursor: the window's `trim_end`. */
    trimEnd(at?: number, { regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("trim_end", regions, { at });
    }

    /**
     * **Slide what the regions show under them** by `by` seconds (signed),
     * or by the nudge value, later or `earlier`, the regions staying where
     * they are: the window's `slip_later` and `slip_earlier`
     * (Alt+Shift+Right, Alt+Shift+Left).
     */
    slip(by?: number, { earlier = false, regions }: RegionVerbOptions & { earlier?: boolean } = {}): Promise<boolean> {
        if (by !== undefined) return this.regionVerb("slip", regions, { at: Number(by) });
        return this.regionVerb(earlier ? "slip_earlier" : "slip_later", regions);
    }

    /**
     * **Put each region's** `"start"`, `"end"` or `"snap"` point at `at`, or
     * at the position cursor: the window's `align_start`, `align_end` and
     * `align_snap`.
     */
    align(edge: "start" | "end" | "snap" = "start", at?: number, { regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb(at === undefined ? `align_${edge}` : "align", regions, { at, edge });
    }

    /** **Set the first region's snap point at** `at`, or at the position cursor: the window's `snap_point`. */
    snapPoint(at?: number, { regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("snap_point", regions, { at });
    }

    /** **Split the regions at every line of the grid**: the window's `split_grid`. */
    splitGrid({ regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("split_grid", regions);
    }

    /** **Split the regions where something starts in them**, read off their takes' peaks: the window's `split_transients`. */
    splitTransients({ regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("split_transients", regions);
    }

    /**
     * **Take out of the regions what is under `threshold` dB** for at least
     * `shortest` seconds, keeping `pad` seconds at each edge of what stays:
     * the window's `strip_silence`.
     */
    stripSilence(threshold = -48, shortest = 0.1, pad = 0.01, { regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("strip_silence", regions, {
            threshold: Number(threshold),
            shortest: Number(shortest),
            pad: Number(pad),
        });
    }

    /** **Read the regions backwards**, or forwards again; linked copies follow. The window's `reverse`. */
    reverse({ regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("reverse", regions);
    }

    /**
     * **Stretch the regions** to `factor` times their length, each reading
     * what it read at a playrate `factor` times slower and kept at its pitch;
     * its fades, curves and snap point scale with it. A hand does it with
     * Ctrl on an edge.
     */
    stretch(factor: number, { regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("stretch", regions, { factor: Number(factor) });
    }

    /**
     * **Transpose the regions to** `semitones`, apart from what their playrate
     * does to their pitch; linked copies follow. The inspector's Pitch.
     */
    transpose(semitones: number, { regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("transpose", regions, { semitones: Number(semitones) });
    }

    /**
     * **Give the regions' fades a shape**: their fade `"in"` or `"out"`, which
     * keeps its length. `shape` is an envelope segment's, by name (`"wel"` is
     * equal power, `"lin"`, `"sin"`, `"sqr"`, `"cub"`), and `curve` the
     * curvature a `"curve"` one has. The window's `fade_in_*` and `fade_out_*`.
     */
    fadeShape(side: "in" | "out", shape: string, curve = 0, { regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("fade_shape", regions, { edge: side, shape, curve: Number(curve) });
    }

    /**
     * **Keep the regions at their pitch** when their speed changes, or read
     * them as a tape again (`on` false); with no `on`, on unless every one
     * has it. Linked copies follow. The window's `keep_pitch`.
     */
    keepPitch(on?: boolean, { regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("keep_pitch", regions, { on });
    }

    /**
     * **Keep the regions' formants** when they are transposed, or move them
     * with the pitch (`on` false); with no `on`, on unless every one has it.
     * Linked copies follow. The window's `keep_formants`.
     */
    keepFormants(on?: boolean, { regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("keep_formants", regions, { on });
    }

    /**
     * **How the regions' channels reach their outputs**: `"normal"`,
     * `"swap"`, `"mono"`, `"left"` or `"right"`; linked copies follow. The
     * window's `channels_*`.
     */
    channels(mode: "normal" | "swap" | "mono" | "left" | "right", { regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb(`channels_${mode}`, regions);
    }

    /** **Invert the polarity** of the regions' `channel`, or of every channel: the window's `polarity`. */
    polarity(channel?: number, { regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("polarity", regions, { channel });
    }

    /**
     * **The MIDI output boxes of notes play out of**, by its name
     * (`GuiHost.midiOutputs`), whichever track they are on, or their track's
     * again when `name` is not given (Region > MIDI output): the window's
     * `region_midi_output`.
     */
    regionMidiOutput(name?: string, { regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("region_midi_output", regions, { output: name ?? "" });
    }

    /** **Set each region's level so its peak reaches `target` dB**, read off its take's peaks: the window's `normalize`. */
    normalize(target = 0, { regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("normalize", regions, { target: Number(target) });
    }

    /**
     * **Write the copied box's attributes onto the regions**: by default its
     * level, edges and curves; `facets` names others. The window's
     * `paste_attributes`.
     */
    pasteAttributes(facets?: string[], { regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("paste_attributes", regions, { facets });
    }

    /**
     * **Write the first region's attributes onto its kin**: the regions over
     * the same `"source"`, or of the same `"name"`. The window's
     * `propagate`.
     */
    propagate(facets?: string[], kin: "source" | "name" = "source", { regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("propagate", regions, { facets, kin });
    }

    /**
     * **Read `source` instead**, or the source chosen in the list: in the
     * regions, or `everywhere` their source is read. The window's
     * `replace_source` and `replace_source_all`.
     */
    replaceSource(source?: number, { everywhere = false, regions }: RegionVerbOptions & { everywhere?: boolean } = {}): Promise<boolean> {
        return this.regionVerb(everywhere ? "replace_source_all" : "replace_source", regions, { source });
    }

    /** **Make the regions one group**: the window's `group` (Ctrl+G). */
    group({ regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("group", regions);
    }

    /** **Undo the regions' groups**: the window's `ungroup` (Ctrl+Shift+G). */
    ungroup({ regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("ungroup", regions);
    }

    /** **Make the group last undone one group again**: the window's `regroup`. */
    regroup(): Promise<boolean> {
        return this.regionVerb("regroup");
    }

    /** **Link the regions as copies of one another**: the window's `link`. */
    link({ regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("link", regions);
    }

    /** **Make the regions independent of their copies**: the window's `unique`. */
    unique({ regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb("unique", regions);
    }

    /** **What a tempo change does to the regions**: `"time"`, `"beats"` or `"stretched"`. The window's `timebase_*`. */
    timebase(base: "time" | "beats" | "stretched", { regions }: RegionVerbOptions = {}): Promise<boolean> {
        return this.regionVerb(`timebase_${base}`, regions);
    }

    private async policies(): Promise<Record<string, unknown>> {
        return this.editorVerb({ verb: "policies" });
    }

    /**
     * **What closes up behind a delete** and moves for an insert: `"off"`,
     * `"track"` or `"all"`: the Edit menu's Ripple, the window's own,
     * passed to every verb.
     */
    async ripple(): Promise<string> {
        return String((await this.policies()).ripple ?? "off");
    }

    /** Sets the window's ripple. */
    async setRipple(ripple: "off" | "track" | "all"): Promise<void> {
        await this.verb(`ripple_${ripple}`);
    }

    /**
     * **What a box placed over another does to it**: `"layer"`, `"replace"`
     * or `"crossfade"`, the Edit menu's Overlap. A layer and a crossfade are
     * the multitrack's own default (`Multitrack.crossfade`, an edit); a
     * replace is the window's.
     */
    async overlap(): Promise<string> {
        return String((await this.policies()).overlap ?? "layer");
    }

    /** Sets what an overlap does. */
    async setOverlap(overlap: "layer" | "replace" | "crossfade"): Promise<void> {
        await this.verb(`overlap_${overlap}`);
    }

    /**
     * **Whether automation follows the edits**: a box moved, copied or pasted
     * takes the span of its track's curves under it: the Edit menu's entry,
     * the window's own.
     */
    async follows(): Promise<boolean> {
        return Boolean((await this.policies()).follows);
    }

    /** Sets whether automation follows the edits. */
    async setFollows(on: boolean): Promise<void> {
        if (Boolean(on) !== (await this.follows())) {
            await this.verb("follows");
        }
    }

    /**
     * **What a paste does to what is under it**: `"merge"`, `"overwrite"` or
     * `"insert"`: the Edit menu's Paste mode, the window's own.
     */
    async pasteMode(): Promise<string> {
        return String((await this.policies()).paste ?? "merge");
    }

    /** Sets what a paste does to what is under it. */
    async setPasteMode(mode: "merge" | "overwrite" | "insert"): Promise<void> {
        await this.verb(`paste_${mode}`);
    }

    /**
     * **What the window's time ruler counts in**: `"beats"` (bars and beats,
     * through the tempo map), `"time"` (minutes and seconds), `"samples"`, or a
     * timecode at a standard frame rate, `"timecode_"` and its rate
     * (`"timecode_25"`, `"timecode_29_97_drop"`; `timecode` writes one)
     * -- the View menu's Ruler, the window's own and no edit. The multitrack's ruler is over its tracks, bars and beats
     * until another is chosen.
     */
    async ruler(): Promise<string> {
        return this.rulerUnit();
    }

    /** Sets what the window's time ruler counts in: no edit. */
    setRuler(unit: RulerUnit): Promise<void> {
        return this.chooseRuler(unit);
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

    // ---- what the hand holds ----

    /** The regions of the boxes the window holds. @internal */
    async marked(): Promise<Region[]> {
        if (this.closed) return [];
        const held = ((await this.query("selected")).selected ?? []) as number[];
        const multitrack = this.multitrack;
        return multitrack === null ? [] : held.map((region) => multitrack.viewOf(Region, Number(region)));
    }

    /** Holds the boxes of `regions` in the window. @internal */
    async mark(regions: Iterable<Region> | null): Promise<void> {
        if (this.closed) return;
        await this.act("select", { regions: [...(regions ?? [])].map((region) => region.ident) });
    }

    // ---- a box's roll ----

    /**
     * **The roll of a box of notes**, as a double click on the box opens it:
     * `region`, a {@link Region} whose box reads a sequence of events, edited
     * in a window of its own, opened if none is open over it, in the
     * multitrack's history -- an edit in either window is undone from both, and
     * the roll goes when the multitrack does. The roll keeps to what the box
     * plays of its sequence ({@link NotesEditor.keepToBox}): one already open
     * over it, from another box, goes to this one's part.
     *
     * Answers the roll's {@link NotesEditor}, the one this handler answered
     * before while that window is open. Its `structure` is the multitrack's
     * `EventSequence` for the box, the window's while it is open as a notes
     * editor's is.
     *
     * Rejects with a `RangeError` for a box that holds no notes.
     */
    async openRoll(region: Region): Promise<NotesEditor> {
        const named = (region.content.window ?? {}).source as Extra | undefined;
        const id = typeof named?.source === "number" ? named.source : null;
        const held = this.file === null || id === null ? undefined : this.file.sources?.get(id);
        if (held !== undefined && held.sequence == null) throw new RangeError("the box holds no notes");
        const answer = (await this.call({ roll: region.ident })) as { window: number };
        const window = Number(answer.window);
        this.#rolls = this.#rolls.filter((roll) => !roll.closed);
        const open = this.#rolls.find((roll) => roll.id === window);
        if (open !== undefined) return open;
        // one the window made or brought in, which the file as the page read it
        // has not: the roll gives the page what the window holds
        const roll = new NotesEditor(held?.sequence ?? new EventSequence(), { title: `notes ${id}` });
        // the host opened it for this page without a `/gui_app_open`
        const host = this.host as GuiHost;
        host.holdOpen(window);
        await roll.hold(host, window);
        this.#rolls.push(roll);
        return roll;
    }

    /** The rolls this handler answered. */
    #rolls: NotesEditor[] = [];

    // ---- the transport, and what is heard ----

    /** **The multitrack's transport** ({@link MultitrackTransport}). */
    get transport(): MultitrackTransport {
        return new MultitrackTransport(this);
    }

    /**
     * **What the engine plays**: each track's meter levels by track id
     * (`tracks`), and the samples played as silence for want of a frame read
     * in time since the engine opened (`starved`).
     */
    async output(): Promise<Record<string, any>> {
        return this.query("output");
    }

    // ---- saving ----

    /**
     * **Write the multitrack as the edits have left it**: over the file it was
     * opened from, or, given a `path`, there, which a later `save` then writes
     * over. An untitled one needs a `path` the first time. Every file inside
     * the multitrack's folder, or inside its project ({@link Project}), is
     * written relative to it. With no `path`, a file another program changed since it was
     * read, or one holding more than this writes, is not written over and
     * the save rejects saying why: naming the path, this one included,
     * writes it. Resolves to the path written.
     */
    async save(path: string | null = null): Promise<string> {
        const args = path === null ? {} : { path: this.sent(path) };
        const answer = ((await this.act("save", args)) ?? {}) as Record<string, any>;
        const written = String(answer.destination ?? args.path ?? this.filed);
        this.filed = written;
        return written;
    }

    // ---- the window's multitrack ----

    /**
     * **A new, untitled multitrack in the window**, as its File > New puts one
     * there. The window lets go of the multitrack it was opened over: this
     * multitrack holds what the window left it as, as a close leaves it, and
     * the window goes on as the host's own.
     */
    async newFile(): Promise<void> {
        await this.act("new_file");
    }

    /**
     * **The file at `path` in the window**, as its File > Open opens
     * one, letting go of the multitrack it was opened over as
     * {@link MultitrackEditor.newFile} does. A multitrack another window of the
     * host holds is not opened twice: that window comes forward and this
     * rejects.
     */
    async openFile(path: string): Promise<void> {
        await this.act("open", { path: this.sent(path) });
    }

    /**
     * **No multitrack in the window**, as its File > Close file leaves it,
     * letting go of the one it was opened over as
     * {@link MultitrackEditor.newFile} does.
     */
    async closeFile(): Promise<void> {
        await this.act("close_file");
    }

    // ---- importing ----

    /**
     * **Sound files brought into the multitrack**, as File > Import > Audio
     * file... brings them: each file a source of the multitrack, and a box of
     * its whole length starting at `at` (seconds; the window's mark when not
     * given). The first goes on `track`, on top of what it overlaps there;
     * each further one on a new track of its own right below it. With no
     * `track` every file goes on a new track at the end, named after its
     * file and as wide as it. One entry of the history: one undo takes its
     * boxes back and leaves the files in the list of sources.
     *
     * A file is read where it is, and never written. With `copy` it is
     * copied into the multitrack's `audio/` folder first, and the multitrack reads
     * the copy; a compressed file (FLAC, Ogg, MP3...) is always decoded
     * there, since a box reads its samples in place. Either needs a multitrack
     * with a folder: an untitled one outside a project refuses them, saying so.
     *
     * With `place: false` the files are only the multitrack's sources, on no
     * track: its list of sources (the `sources` panel) shows them, to be
     * placed later with {@link place} or by dragging them onto the tracks.
     *
     * Resolves to the sources the files became, in order, once they are
     * placed.
     */
    async importAudio(
        paths: string | Iterable<string>,
        options: { copy?: boolean; at?: number; track?: Track; place?: boolean } = {},
    ): Promise<number[]> {
        const list = (typeof paths === "string" ? [paths] : [...paths]).map((path) => this.sent(path));
        const args: Record<string, unknown> = {
            kind: "audio",
            paths: list,
            copy: Boolean(options.copy),
            place: options.place ?? true,
        };
        if (options.at !== undefined) args.at = Number(options.at);
        if (options.track !== undefined) args.track = options.track.ident;
        const answer = ((await this.actFollowed("import", args)) ?? {}) as { sources?: number[] };
        return (answer.sources ?? []).map(Number);
    }

    /**
     * **MIDI files brought into the multitrack**, as File > Import > MIDI
     * file... brings them: a Standard MIDI File, a MIDI 2.0 Clip File or a
     * sequence's own ({@link EventSequence.save}), placed at `at` (seconds; the
     * window's mark when not given) on `track` and below it, as
     * {@link MultitrackEditor.importAudio} places sound files, a box of notes as
     * long as its sequence sounds.
     *
     * With `split` (the default) each MIDI track of a file that plays notes
     * is a sequence of its own on a track of its own, named after it;
     * without, the file is one box, and the multitrack names the file itself --
     * an edit of it is saved into the multitrack's folder, never over it.
     * `tempo` says whether the multitrack takes the first file's tempo map;
     * left out, it takes it where the multitrack holds no region yet. One
     * entry of the history, the tempo with it.
     *
     * Resolves to the sources the files' sequences became, in order.
     */
    async importMidi(
        paths: string | Iterable<string>,
        options: { split?: boolean; tempo?: boolean; at?: number; track?: Track } = {},
    ): Promise<number[]> {
        const list = (typeof paths === "string" ? [paths] : [...paths]).map((path) => this.sent(path));
        const args: Record<string, unknown> = { kind: "midi", paths: list, split: options.split ?? true };
        if (options.tempo !== undefined) args.tempo = Boolean(options.tempo);
        if (options.at !== undefined) args.at = Number(options.at);
        if (options.track !== undefined) args.track = options.track.ident;
        const answer = ((await this.actFollowed("import", args)) ?? {}) as { sources?: number[] };
        return (answer.sources ?? []).map(Number);
    }

    /**
     * **An empty box of notes**, to write a part into, as Track > Add notes
     * box makes one: from `start` to `end` (seconds), a bar long with no
     * `end`, and over the window's time range, or from its mark on, with
     * neither. It goes on `track` (the track held when not given) and takes its
     * name; with no track held either, on a new one at the end.
     *
     * Its sequence counts from the bar the box starts in, by the multitrack's
     * tempo and meter. One entry of the history. Answers the source the
     * sequence became.
     */
    async addNotes(track?: Track, start?: number, end?: number): Promise<number> {
        const args: Record<string, unknown> = { kind: "notes" };
        if (track !== undefined) args.track = track.ident;
        if (start !== undefined) args.at = Number(start);
        if (end !== undefined) args.end = Number(end);
        const answer = ((await this.actFollowed("import", args)) ?? {}) as { sources?: number[] };
        return Number((answer.sources ?? [])[0]);
    }

    // ---- the sources ----

    /**
     * **One verb over a chain**, as the effects' panel does it, over the
     * chain of `owner` (`"master"`, a {@link Track} or a {@link Region}) or
     * the one the panel shows.
     */
    private effectsVerb(verb: string, owner: ChainOwner | undefined, numbers: Record<string, unknown> = {}): Promise<boolean> {
        const args: Record<string, unknown> = { ...numbers };
        if (owner !== undefined) args.owner = chainOwner(owner);
        if (args.into !== undefined) args.into = chainOwner(args.into as ChainOwner);
        return this.regionVerb(verb, undefined, args);
    }

    /**
     * **Show the chain of** `owner` in the effects' panel, opened if it is
     * not shown, as the `E` of a track's header and of a box does: the master
     * (`"master"`), a track or a region. With `processes`, the processes of
     * the region `owner` instead ({@link Region.processes}), which a render
     * sets and the panel shows to be read. No edit.
     */
    showEffects(owner: ChainOwner, options: { processes?: boolean } = {}): Promise<boolean> {
        if (options.processes) {
            if (!(owner instanceof Region)) throw new TypeError("only a Region has processes");
            return this.regionVerb("show_effects", undefined, { owner: { processes: owner.ident } });
        }
        return this.effectsVerb("show_effects", owner);
    }

    /**
     * **Insert an effect of the def** `defName` at the end of the chain, or at
     * place `at` from its first: one edit.
     */
    insertEffect(defName: string, options: { owner?: ChainOwner; at?: number; name?: string } = {}): Promise<boolean> {
        return this.effectsVerb("insert_effect", options.owner, { def: defName, to: options.at, name: options.name });
    }

    /** **Remove the effect** whose id in its chain is `effect`: one edit. */
    removeEffect(effect: number, options: { owner?: ChainOwner } = {}): Promise<boolean> {
        return this.effectsVerb("remove_effect", options.owner, { effect });
    }

    /** **Move the effect** `effect` to place `to` of its chain. */
    moveEffect(effect: number, to: number, options: { owner?: ChainOwner } = {}): Promise<boolean> {
        return this.effectsVerb("move_effect", options.owner, { effect, to });
    }

    /**
     * **Bypass the effect** `effect`, or not; the other state when `bypass`
     * is not given. It is heard as what it is given, faded.
     */
    bypassEffect(effect: number, bypass?: boolean, options: { owner?: ChainOwner } = {}): Promise<boolean> {
        return this.effectsVerb("bypass_effect", options.owner, { effect, bypass });
    }

    /**
     * **Bypass every effect of a chain**, or let them be heard again as they
     * were: one bypassed by itself before stays so. The other state when
     * `bypass` is not given; **Bypass Effects** in the menu of a track and of
     * a box. One edit.
     */
    bypassEffects(bypass?: boolean, options: { owner?: ChainOwner } = {}): Promise<boolean> {
        return this.effectsVerb("bypass_effects", options.owner, { bypass });
    }

    /**
     * **Set control** `control` of the effect `effect` to `value`, as its
     * panel's widget does: one edit.
     */
    setEffect(effect: number, control: string, value: number, options: { owner?: ChainOwner } = {}): Promise<boolean> {
        return this.effectsVerb("set_effect", options.owner, { effect, control, value: Number(value) });
    }

    /**
     * **Say what the effect** `effect` **listens to** beside what it processes,
     * where its def has a sidechain: the bus `bus`, or the track `track`, which
     * is sent to one before its fader (to a bus it is sent to already that
     * feeds no track, or to a new one). With neither it listens to what it is
     * given, and a plugin to what it does with nothing connected. One edit.
     */
    setSidechain(
        effect: number,
        options: { bus?: number; track?: Track; owner?: ChainOwner } = {},
    ): Promise<boolean> {
        const { bus, track, owner } = options;
        const fed = bus !== undefined ? { bus } : track !== undefined ? { track: track.ident } : {};
        return this.effectsVerb("set_sidechain", owner, { effect, ...fed });
    }

    /**
     * **Copy the chain** of `owner` (or the one shown) to the end of the chain
     * of `into`, each effect with its values: one edit.
     */
    copyEffects(into: ChainOwner, options: { owner?: ChainOwner } = {}): Promise<boolean> {
        return this.effectsVerb("copy_effects", options.owner, { into });
    }

    /**
     * **Copy the effect** `effect` with its values and a plugin's own state,
     * for `pasteEffect` and `replaceEffect`, as **Copy** in the effects' panel
     * and in the menu of an effect of a strip do. The window keeps the last
     * one copied. No edit.
     */
    copyEffect(effect: number, options: { owner?: ChainOwner } = {}): Promise<boolean> {
        return this.effectsVerb("copy_effect", options.owner, { effect });
    }

    /**
     * **Put the effect copied in a chain** (`copyEffect`): after the effect
     * `effect`, at place `at` from its first, or at its end with neither. Any
     * chain of the multitrack takes it; what it listens to beside what it
     * processes goes with it. One edit.
     */
    pasteEffect(effect?: number, options: { owner?: ChainOwner; at?: number } = {}): Promise<boolean> {
        return this.effectsVerb("paste_effect", options.owner, { effect, to: options.at });
    }

    /**
     * **Replace the effect** `effect` by one of the def `defName`, at its
     * defaults, or by the one copied (`copyEffect`) with none. It stands in
     * the same place and stays bypassed if the other was; the curves over the
     * other's controls go with it. One edit.
     */
    replaceEffect(
        effect: number,
        defName?: string,
        options: { owner?: ChainOwner; name?: string } = {},
    ): Promise<boolean> {
        const { owner, name } = options;
        return this.effectsVerb("replace_effect", owner, { effect, name, def: defName });
    }

    /**
     * **The presets of the def** `defName`, by name: the ones kept in the
     * data folder, then a plugin's own programs.
     */
    async presets(defName: string): Promise<string[]> {
        return [...((await this.query("presets")).presets[defName] ?? [])];
    }

    /**
     * **Keep what the effect** `effect` **is set to as the preset** `name` of
     * its def: every control's value and a plugin's own state, in the data
     * folder, where every window finds it. One of that name is replaced. No
     * edit.
     */
    async savePreset(effect: number, name: string, options: { owner?: ChainOwner } = {}): Promise<void> {
        await this.effectsVerb("save_preset", options.owner, { effect, preset: name });
    }

    /**
     * **Set the effect** `effect` **to the preset** `name` of its def
     * (`presets`), one kept or a program of its plugin: one edit. A name its
     * def does not have changes nothing, and the status bar says so.
     */
    loadPreset(effect: number, name: string, options: { owner?: ChainOwner } = {}): Promise<boolean> {
        return this.effectsVerb("load_preset", options.owner, { effect, preset: name });
    }

    /**
     * **Open the plugin's own editor** of the effect `effect`, a window the
     * plugin draws on the machine the engine runs on. What a hand moves there
     * is an edit of the effect's values, a drag one entry of the history, as
     * in the panel; opening it is no edit. Refused with the reason when the
     * effect is not a plugin, is not heard, or the engine hosts no plugins.
     */
    openEffectEditor(effect: number, options: { owner?: ChainOwner } = {}): Promise<boolean> {
        return this.effectsVerb("open_effect_editor", options.owner, { effect });
    }

    /**
     * **Set what plays the notes of** `track`, as its strip's instrument does:
     * the def `defName`, at its defaults, or the default instrument with none.
     * One edit. In the chain's verbs a track's instrument is the effect `0`:
     * `setEffect` sets its controls and `openEffectEditor` opens a plugin's
     * own editor.
     */
    setInstrument(track: Track, defName?: string, options: { name?: string } = {}): Promise<boolean> {
        return this.effectsVerb("set_instrument", track, { def: defName, name: options.name });
    }

    private async mixer(): Promise<Record<string, unknown>> {
        return (await this.coreCall("mixer")) as Record<string, unknown>;
    }

    /**
     * **Whether a solo is exclusive**: a track soloed, from a header or the
     * mixer, lets go of every other solo. The window's mode, Track > Exclusive
     * solo.
     */
    async soloExclusive(): Promise<boolean> {
        return Boolean((await this.mixer()).solo_exclusive ?? false);
    }

    /** Makes a solo exclusive or not: no edit. */
    async setSoloExclusive(on: boolean): Promise<void> {
        if (Boolean(on) !== (await this.soloExclusive())) await this.verb("solo_exclusive");
    }

    /**
     * **Whether the window's quick link is on**: a link set of every attribute
     * over the tracks of the boxes held when it was turned on, never stored.
     * Track > Quick link (Alt+L).
     */
    async quickLink(): Promise<boolean> {
        return Boolean((await this.mixer()).quick_link ?? false);
    }

    /** Turns the quick link on or off: no edit. */
    async setQuickLink(on: boolean): Promise<void> {
        if (Boolean(on) !== (await this.quickLink())) await this.verb("quick_link");
    }

    private linkVerb(verb: string, tracks: Iterable<Track> | undefined, numbers: Record<string, unknown> = {}): Promise<boolean> {
        const args: Record<string, unknown> = {};
        for (const [key, value] of Object.entries(numbers)) if (value !== undefined) args[key] = value;
        if (tracks !== undefined) args.tracks = [...tracks].map((t) => t.ident);
        return this.regionVerb(verb, undefined, args);
    }

    /**
     * **A link of** `tracks` (the tracks held when none are given), sharing
     * the selection, its rows' height, its take lanes shown and every mix
     * attribute, relative, unless `edit`, `height`, `lanes`, `mix` (a list of
     * `"gain"`, `"pan"`, `"mute"`, `"solo"`, `"sends"`, `"inserts"`) or
     * `relative` say otherwise. A link carries no signal. One edit.
     */
    makeLink(
        tracks?: Iterable<Track>,
        options: {
            name?: string;
            edit?: boolean;
            mix?: string[];
            relative?: boolean;
            height?: boolean;
            lanes?: boolean;
        } = {},
    ): Promise<boolean> {
        return this.linkVerb("make_link", tracks, options);
    }

    /**
     * **Link** `link` (its id) **changed**, each value given: its members, its
     * name, what it shares, whether it acts. One edit.
     */
    setLink(
        link: number,
        options: {
            tracks?: Iterable<Track>;
            name?: string;
            edit?: boolean;
            mix?: string[];
            relative?: boolean;
            active?: boolean;
            height?: boolean;
            lanes?: boolean;
        } = {},
    ): Promise<boolean> {
        const { tracks, ...values } = options;
        return this.linkVerb("set_link", tracks, { link, ...values });
    }

    /** **Link** `link` **removed**; its tracks stay. One edit. */
    removeLink(link: number): Promise<boolean> {
        return this.linkVerb("remove_link", undefined, { link });
    }

    /**
     * **A VCA over** `tracks` (those of the boxes held when none are given): a
     * track of its own named `name`, with no audio, whose fader, mute and curve
     * scale theirs without moving their faders. One edit.
     */
    makeVca(tracks?: Iterable<Track>, options: { name?: string } = {}): Promise<boolean> {
        return this.linkVerb("make_vca", tracks, options);
    }

    /** **One verb of the routing**, as the mixer does it, over `track`. */
    private mixerVerb(verb: string, track: Track | undefined, numbers: Record<string, unknown> = {}): Promise<boolean> {
        const args: Record<string, unknown> = {};
        for (const [key, value] of Object.entries(numbers)) if (value !== undefined) args[key] = value;
        if (track !== undefined) args.track = track.ident;
        return this.regionVerb(verb, undefined, args);
    }

    /** **A new bus** of the session, `channels` wide: one edit. */
    addBus(channels = 2, name?: string): Promise<boolean> {
        return this.mixerVerb("add_bus", undefined, { channels, name });
    }

    /**
     * **Where** `track`'s **output goes**: the bus `bus` (an id), its parent
     * with `null` (the group that sums it, or the master), `"master"`, the
     * master past its group, or `"none"`, nowhere, the track heard by its sends
     * alone. One edit.
     */
    setOutput(track: Track, bus: number | "master" | "none" | null): Promise<boolean> {
        return this.mixerVerb("set_output", track, { bus });
    }

    /**
     * **What** `track` **is fed by**: the bus `bus`, which makes it a bus
     * track or a return, or its regions with `null`. One edit, refused for a
     * group, which is fed by the tracks it sums.
     */
    setInput(track: Track, bus: number | null): Promise<boolean> {
        return this.mixerVerb("set_input", track, { bus });
    }

    /**
     * **A send of** `track` **to the bus** `to`, at `tap` (`"pre_effects"`,
     * `"pre_fader"`, `"post_fader"`, the default), its level, pan and mute:
     * one edit.
     */
    addSend(
        track: Track,
        to: number,
        options: { tap?: string; level?: number; pan?: number; muted?: boolean } = {},
    ): Promise<boolean> {
        return this.mixerVerb("add_send", track, { to, ...options });
    }

    /** **Send** `send` **of** `track` changed, each value given: one edit. */
    setSend(
        track: Track,
        send: number,
        options: { to?: number; tap?: string; level?: number; pan?: number; muted?: boolean } = {},
    ): Promise<boolean> {
        return this.mixerVerb("set_send", track, { send, ...options });
    }

    /** **Send** `send` **of** `track` removed: one edit. */
    removeSend(track: Track, send: number): Promise<boolean> {
        return this.mixerVerb("remove_send", track, { send });
    }

    /**
     * **A new bus from a send**: a bus, a track fed by it named `name` (`Bus N`
     * when none is named), and `track`'s send `send` turned to it (a new send
     * after the fader when none is named). One edit.
     */
    newBus(track: Track, options: { send?: number; name?: string } = {}): Promise<boolean> {
        return this.mixerVerb("new_bus", track, options);
    }

    /**
     * **A group over** `tracks` (the tracks held when none are given, and an
     * empty group when none is held): a track above the first of them, in the
     * group that held it, that holds them and sums them through a bus of its
     * own, so the tracks it holds that name no output are heard through it.
     * With `beside` (and no tracks) an empty group is made beside that track,
     * as {@link MultitrackEditor.addTrack} places a track. Named `Group N`
     * when `name` is not given. One edit.
     */
    makeGroup(
        tracks?: Iterable<Track>,
        options: { name?: string; beside?: Track; below?: boolean } = {},
    ): Promise<boolean> {
        return this.mixerVerb("make_group", undefined, besideArgs(tracks, options));
    }

    /**
     * **A folder over** `tracks`, as {@link MultitrackEditor.makeGroup} makes a
     * group, that does not sum: it only holds them, and has no strip.
     * `beside` and `below` place an empty one as they do there.
     * {@link MultitrackEditor.folderSum} turns it into a group. One edit.
     */
    makeFolder(
        tracks?: Iterable<Track>,
        options: { name?: string; beside?: Track; below?: boolean } = {},
    ): Promise<boolean> {
        return this.mixerVerb("make_folder", undefined, besideArgs(tracks, options));
    }

    /**
     * **`track` called `name`** (a track, a group or a folder alike); an empty
     * name gives it its kind's default, `Track N`, `Group N` or `Folder N` --
     * a header's name typed over after a double click. One edit.
     */
    renameTrack(track: Track, name: string): Promise<boolean> {
        return this.mixerVerb("rename_track", undefined, { track: track.ident, name: String(name) });
    }

    /**
     * **Write** `comment` **about** `track`: free text, as the inspector's
     * field over the track held writes it; `null`, or an empty one, takes it
     * away ({@link Track.comment}). One edit.
     */
    commentTrack(track: Track, comment: string | null): Promise<boolean> {
        return this.mixerVerb("comment_track", undefined,
            { track: track.ident, comment: comment ?? undefined });
    }

    /**
     * **A new track beside** `beside`, at its level: right above it, or with
     * `below` right below it and everything it holds, in the group that holds
     * it -- a track's menu's *New Track*. One edit.
     */
    addTrack(beside: Track, options: { below?: boolean } = {}): Promise<boolean> {
        return this.mixerVerb("add_track", undefined, {
            beside: beside.ident,
            below: options.below ?? false,
        });
    }

    /**
     * **A new track of notes**, placed as {@link MultitrackEditor.addTrack}
     * places a track, or under them all with no `beside`: one with the
     * server's own instrument, so it records what is played at the MIDI input
     * and not the sound card. Another instrument is set in its chain. One edit.
     */
    addNotesTrack(beside?: Track, options: { below?: boolean } = {}): Promise<boolean> {
        return this.mixerVerb("add_notes_track", undefined, {
            beside: beside?.ident,
            below: options.below ?? false,
        });
    }

    /**
     * **Put** `tracks` **in** `folder`, a group or a folder (the tracks held
     * when none are given), after the tracks it holds, or take each out of the
     * one that holds it with no `folder`, as Track > Remove from group
     * does. A track whose group is among them goes with it. One edit.
     */
    setFolder(tracks?: Iterable<Track>, folder?: Track): Promise<boolean> {
        const ids = tracks === undefined ? undefined : [...tracks].map((t) => t.ident);
        return this.mixerVerb("set_folder", undefined, { tracks: ids, folder: folder?.ident });
    }

    /**
     * **Turn a folder into a group, or a group into a folder**: its sum on or
     * off (the first group or folder held when none is given; the other state
     * when `sum` is not given). On, a bus of its own feeds it and the tracks
     * it holds that name no output go to it; off, it only holds them and has
     * no strip, and its bus goes when nothing else uses it. One edit.
     */
    folderSum(folder?: Track, sum?: boolean): Promise<boolean> {
        return this.mixerVerb("folder_sum", folder, { sum });
    }

    /**
     * **The master made** `channels` **wide**, one to eight, as the choice in
     * its strip makes it (Mono, Stereo, 3.0, Quad, 5.0, 5.1, 7 channels, 7.1):
     * what every track's output is mixed into and a render writes
     * ({@link Multitrack.channels}). One edit.
     */
    setMasterWidth(channels: number): Promise<boolean> {
        return this.mixerVerb("set_master_width", undefined, { channels: Math.trunc(channels) });
    }

    /**
     * **Where** `track` **is metered**: `"post_fader"`, `"pre_fader"` or
     * `"pre_effects"`, as its strip's choice under the meter sets it
     * ({@link Track.meterTap}). One edit.
     */
    setMeterTap(track: Track, tap: string): Promise<boolean> {
        return this.mixerVerb("set_meter_tap", track, { tap });
    }

    /**
     * **Open a section of the strip of** `owner` (`"master"` or a
     * {@link Track}) in the mixer, over its pan and its fader: `"input"`,
     * `"effects"` or `"sends"`, as the icon of its first line does. With no
     * `section`, the strip shows its fader again. The window's state, so no
     * edit; the master has its effects alone, and a VCA none.
     */
    stripSection(owner: "master" | Track, section?: StripSection): Promise<boolean> {
        return this.effectsVerb("strip_section", owner, { section });
    }

    /**
     * **The sections open in the mixer**, each as `[owner, section]`:
     * `"master"` or the {@link Track}, and the section's word.
     */
    async stripSections(): Promise<["master" | Track | undefined, StripSection][]> {
        const open = ((await this.mixer()).strip_sections ?? []) as [
            "master" | { track: number },
            StripSection,
        ][];
        const tracks: Track[] = [...(this.multitrack?.tracks ?? [])];
        return open.map(([owner, section]) => [
            owner === "master" ? owner : tracks.find((t) => t.ident === owner.track),
            section,
        ]);
    }

    /**
     * **Fold** `folder` **or unfold it**: the tracks it holds hidden from the
     * stack, or shown again; the other state when `folded` is not given. With
     * no `folder`, every folder is folded where any is open and unfolded
     * where all are folded, as Track > Fold/Unfold folders does. The
     * window's state, so no edit; a track that is not a folder is refused.
     */
    fold(folder?: Track, folded?: boolean): Promise<boolean> {
        return this.mixerVerb("fold", folder, { folded });
    }

    /**
     * **The folders this window folds**, as the {@link Track} of each, in the
     * multitrack's order.
     */
    folded(): Promise<Track[]> {
        return this.mixerTracks("folded");
    }

    /**
     * **What the row of** `folder` **shows**: `"sum"`, the sum of what the
     * group or the folder holds, or `"minimap"`, a strip per box in its
     * track's band; the other one when `view` is not given. With no folder,
     * those of the groups and folders held. The window's state, as a
     * {@link fold} is, and no edit. A group opens on its sum and a folder on
     * its minimap.
     */
    folderView(folder?: Track, view?: "sum" | "minimap"): Promise<boolean> {
        return this.mixerVerb("folder_view", folder, { view });
    }

    /**
     * **The groups and folders whose rows show their sums**, as the
     * {@link Track} of each, in the multitrack's order.
     */
    summed(): Promise<Track[]> {
        return this.mixerTracks("summed");
    }

    /**
     * **The sum of** `folder` **measured**: what reaches the group or the
     * folder, rendered with every effect, curve and send of it, before the
     * group's own effects and fader, and drawn on its row in place of the
     * peaks added from the boxes. The file is the window's own, and no source
     * of the multitrack. An edit that changes the sum puts the added peaks
     * back until it is measured again, or undone. No edit.
     */
    async measureSum(folder: Track): Promise<Record<string, any>> {
        return { ...((await this.actFollowed("measure_sum", { track: folder.ident })) ?? {}) };
    }

    /**
     * **The groups and folders whose sum is measured** as the multitrack now
     * is, as the {@link Track} of each.
     */
    measured(): Promise<Track[]> {
        return this.mixerTracks("measured");
    }

    /** The tracks the window lists under `name`. */
    private async mixerTracks(name: string): Promise<Track[]> {
        const ids = new Set(((await this.mixer())[name] as number[] | undefined) ?? []);
        if (this.multitrack === null) return [];
        return [...this.multitrack.tracks].filter((t) => ids.has(t.ident));
    }

    /**
     * **The tracks the hand holds**, as the {@link Track} of each, in the
     * multitrack's order: those held by their headers, or with none those of
     * the boxes held.
     */
    heldTracks(): Promise<Track[]> {
        return this.mixerTracks("held_tracks");
    }

    /**
     * **Hold** `tracks` **by their headers and bring them into view**, as a
     * row chosen in the list of the tracks does: the boxes held are let go,
     * and a folder folded over one of them is unfolded. No edit.
     */
    holdTracks(tracks: Iterable<Track>): Promise<boolean> {
        return this.mixerVerb("hold_tracks", undefined, { tracks: [...tracks].map((t) => t.ident) });
    }

    /**
     * **Put** `tracks` (those held when none are given) **before the track**
     * `before`, in the order they are in and in the folder that holds it, or
     * after every other and in no folder with none, as a row dragged in the
     * list of the tracks goes. Each goes with what it holds. One edit.
     */
    moveTracks(tracks?: Iterable<Track>, before?: Track): Promise<boolean> {
        const ids = tracks === undefined ? undefined : [...tracks].map((t) => t.ident);
        return this.mixerVerb("move_tracks", undefined, { tracks: ids, before: before?.ident });
    }

    /**
     * **Hide** `tracks` (those held when none are given), or show them with
     * `hidden` false; hidden where any of them is shown when it is not given.
     * A track hidden takes no row and has no strip, nor does what it holds,
     * and it sounds as it did ({@link Track.hidden}). One edit.
     */
    hideTracks(tracks?: Iterable<Track>, hidden?: boolean): Promise<boolean> {
        const ids = tracks === undefined ? undefined : [...tracks].map((t) => t.ident);
        return this.mixerVerb("hide_tracks", undefined, { tracks: ids, hidden });
    }

    /** **Show every track hidden**, as Track > Show all tracks does. One edit. */
    showEveryTrack(): Promise<boolean> {
        return this.mixerVerb("show_every_track", undefined);
    }

    /**
     * **Make** `track` **solo safe**, or not; the other state when `safe` is
     * not given. A solo elsewhere never silences it.
     */
    soloSafe(track: Track, safe?: boolean): Promise<boolean> {
        return this.mixerVerb("solo_safe", track, { safe });
    }

    /**
     * **Sources of the multitrack placed on the tracks**, as dragging their
     * rows of the list onto them places them: a region of each source's whole
     * take starting at `at` (seconds; the window's mark when not given), the
     * first on `track` and each further one on the track below, a new track
     * where there is none; with no `track`, each on a new track at the end.
     * One entry of the history. `sources` are the ids
     * {@link MultitrackEditor.importAudio} resolves to. Resolves to them.
     */
    async place(sources: number | Iterable<number>, options: { at?: number; track?: Track } = {}): Promise<number[]> {
        const list = typeof sources === "number" ? [sources] : [...sources];
        const args: Record<string, unknown> = { sources: list.map((s) => Math.trunc(s)) };
        if (options.at !== undefined) args.at = Number(options.at);
        if (options.track !== undefined) args.track = options.track.ident;
        const answer = ((await this.actFollowed("place", args)) ?? {}) as { sources?: number[] };
        return (answer.sources ?? []).map(Number);
    }

    /**
     * **What the inspector shows of `source`**, a take of the multitrack:
     * `name`, `path`, `container`, `sample_format`, `rate`, `channels`,
     * `frames`, `seconds`, `size` (bytes on disk; `missing` when the file is
     * not there), `tags` and `statistics`, what {@link analyze} measured over
     * the file it reads now, else `null`. Rejects with a `RangeError` for a
     * source that is no take.
     */
    async fileInfo(source: number): Promise<Record<string, any>> {
        const info = await this.coreCall("file_info", { source: Math.trunc(source) });
        if ("refused" in info) throw new RangeError(String(info.refused));
        return { ...info };
    }

    /**
     * **The statistics of `source`'s file**, measured -- what Process >
     * Analyze statistics and the inspector's button measure for the source
     * chosen in the list: `frames`, `rate`, `channels` (per channel `min`,
     * `max`, `peak`, `true_peak`, `dc_offset` and `rms`, linear) and
     * `loudness` (`integrated` in LUFS, `range` in LU, `momentary_max` and
     * `short_term_max`). The multitrack is left as it was. Resolves to them,
     * and the inspector shows them.
     */
    async analyze(source: number): Promise<Record<string, any>> {
        return { ...((await this.act("analyze", { source: Math.trunc(source) })) ?? {}).statistics };
    }

    /** One verb over sources of the list, as its menu does it over the ones chosen there. */
    private sourceVerb(verb: string, sources: number | Iterable<number>, numbers: Record<string, unknown> = {}): Promise<boolean> {
        const named = typeof sources === "number" ? [sources] : [...sources];
        return this.verbWith(verb, { sources: named.map((s) => Math.trunc(s)), ...numbers });
    }

    /**
     * **Open `source` in its editor**, as a double click on its row of the
     * list does: a sound file in the audio editor, a file of notes in the
     * piano roll.
     */
    async openSource(source: number): Promise<void> {
        await this.sourceVerb("open_source", source);
    }

    /**
     * **Hold every box that reads one of `sources`** (an id or several),
     * directly or through a join, and bring their tracks into view.
     */
    async selectSourceBoxes(sources: number | Iterable<number>): Promise<void> {
        await this.sourceVerb("select_source_boxes", sources);
    }

    /**
     * **Read `source`, whose file is missing, from `path`**, where its file is
     * now. The other missing files that are in the folder of `path` are found
     * with it, since what moves is mostly a folder. A source whose file is
     * there is refused, the window saying why, and so is a file that does not
     * read.
     *
     * No edit: an undo leaves it found, and the file saved names the new
     * place. Nothing on the disk is touched. Resolves to whether anything
     * changed.
     */
    findSource(source: number, path: string): Promise<boolean> {
        return this.sourceVerb("find_source", source, { path: this.sent(path) });
    }

    /**
     * **Take `sources` (an id or several) out of the multitrack**: out of its
     * list and of the file it saves. One that a box reads stays, the window
     * saying why, unless `boxes` takes its boxes too, which is one edit; a
     * hand on the window is asked instead. One a frozen track plays always
     * stays, and with one of `sources` staying so do the others.
     *
     * The removal itself is no edit: an undo that puts back a box puts back
     * the source it reads, and otherwise the file is imported again. The file
     * on the disk is never touched. Resolves to whether anything changed.
     */
    removeSources(sources: number | Iterable<number>, options: { boxes?: boolean } = {}): Promise<boolean> {
        return this.sourceVerb("remove_sources", sources, { boxes: Boolean(options.boxes) });
    }

    /** **Choose in the list every source nothing reads.** */
    async selectUnusedSources(): Promise<void> {
        await this.verbWith("select_unused_sources", {});
    }

    /**
     * **Take every source nothing reads out of the multitrack**, as
     * {@link removeSources} does. Resolves to whether anything changed:
     * `false` when each one is in use.
     */
    removeUnusedSources(): Promise<boolean> {
        return this.verbWith("remove_unused_sources", {});
    }

    // ---- renders ----

    /**
     * **The multitrack rendered**, by the four axes of Process > Render...'s
     * form, in the server's offline render, of what plays:
     *
     * - `scope`, what it takes in: `"session"` (everything, from the start to
     *   the end of the last region), `"range"` (everything over `span`, a
     *   `[from, to]` pair of seconds), `"tracks"` (the {@link Track}s of
     *   `tracks`) or `"regions"` (the {@link Region}s of `regions`, over the
     *   span they cover on each track);
     * - `tap`, where the sound is taken: `"source"` (what the regions read,
     *   dry), `"clip"` (with their effects, fades and level), `"pre_fader"`
     *   (the track after its effects), `"post_strip"` (after its fader and
     *   pan), `"through_master"` (its part of the mix) or `"master"` (the
     *   mix);
     * - `destination`, where it goes: `"file"` (one file at `path`),
     *   `"file_per_track"` and `"file_per_region"` (into the folder `path`,
     *   each named after what it renders), `"in_place"` (a region per track
     *   over the span, in place of what it rendered), `"new_track"` (a track
     *   below each) or `"new_lane"` (a take lane of each, made the one that
     *   plays);
     * - `originals`, what becomes of what it rendered where it lands:
     *   `"kept"`, `"muted"` or `"removed"`, and nothing that was not
     *   rendered with it.
     *
     * A render that lands on the multitrack is refused where a stage it was
     * taken after would be heard twice: a track taken after its effects or its
     * strip goes to a `"new_track"`, and the `"master"` to one or to a file.
     *
     * `tail` renders that many seconds past the end, for what rings on.
     * What a file is written in is asked of files alone, and refused where the
     * render lands on the multitrack: `format`, its sample format, any that
     * {@link AudioEditor.save} writes (`"float"` when none is given);
     * `sampleRate`, in whole hertz, the multitrack's when none is given;
     * `dither`, what `"int16"` and `"int8"` are rounded with, as
     * {@link AudioEditor.convertBitDepth} says it; and `container`, the kind of
     * the files written into a folder (`"wav"`, `"w64"` or `"rf64"`), one file
     * being of the kind its `path` ends in.
     *
     * `tier` says how a region whose pitch is not its speed is read:
     * `"real_time"`, as heard (the algorithm {@link Multitrack.realTimeStretch}
     * chose), or `"offline"`, the phase vocoder's offline variant, knowingly
     * not what was heard. What lands on the multitrack is one entry of the
     * history, the files the render made sources of the multitrack's folder.
     * Resolves to the `files` written, the `sources` they are and what read
     * what it stretched (`stretched`, `null` where nothing was):
     * `{ algorithm: "vocoder", variant: "real_time" }` or `"offline"`, or
     * `{ algorithm: "wsola" }`.
     */
    async render(
        options: {
            scope?: string;
            tap?: string;
            destination?: string;
            originals?: string;
            tail?: number;
            tracks?: Iterable<Track | number>;
            regions?: Iterable<Region | number>;
            span?: [number, number];
            path?: string;
            format?: string;
            sampleRate?: number;
            dither?: string;
            container?: string;
            tier?: string;
        } = {},
    ): Promise<Record<string, any>> {
        const scope = options.scope ?? "session";
        let scoped: Record<string, unknown>;
        if (scope === "range") {
            if (options.span === undefined) throw new RangeError("a range is rendered over a span");
            scoped = { kind: "range", from: Number(options.span[0]), to: Number(options.span[1]) };
        } else if (scope === "tracks") {
            scoped = { kind: "tracks", tracks: ids(options.tracks) };
        } else if (scope === "regions") {
            scoped = { kind: "regions", regions: ids(options.regions) };
        } else {
            scoped = { kind: "session" };
        }
        const args: Record<string, unknown> = {
            render: {
                scope: scoped,
                tap: options.tap ?? "master",
                destination: options.destination ?? "file",
                originals: options.originals ?? "kept",
                tail: Number(options.tail ?? 0),
                tier: options.tier ?? "real_time",
            },
        };
        if (options.path !== undefined) args.path = this.sent(options.path);
        if (options.format !== undefined) args.format = options.format;
        if (options.sampleRate !== undefined) args.sample_rate = options.sampleRate;
        if (options.dither !== undefined) args.dither = options.dither;
        if (options.container !== undefined) args.container = options.container;
        return { ...((await this.actFollowed("render", args)) ?? {}) };
    }

    /**
     * **The mix, to one file at `path`**, from the start to the end of the
     * last region and `tail` seconds past it: File > Export > Mixdown...
     * ({@link render} of the master over the session).
     */
    async mixdown(
        path: string,
        options: { tail?: number; format?: string; sampleRate?: number; dither?: string } = {},
    ): Promise<Record<string, any>> {
        return this.render({
            tail: options.tail,
            path,
            format: options.format,
            sampleRate: options.sampleRate,
            dither: options.dither,
        });
    }

    /**
     * **Each track's part of the mix, a file each** in `folder`, named after
     * its track and aligned from the start: File > Export > Stems... over
     * `tracks`, every track when none are given.
     */
    async stems(
        folder: string,
        options: {
            tracks?: Iterable<Track | number>;
            format?: string;
            sampleRate?: number;
            dither?: string;
            container?: string;
        } = {},
    ): Promise<Record<string, any>> {
        return this.render({
            scope: "tracks",
            tap: "through_master",
            destination: "file_per_track",
            tracks: options.tracks ?? [...(this.multitrack?.tracks ?? [])],
            path: folder,
            format: options.format,
            sampleRate: options.sampleRate,
            dither: options.dither,
            container: options.container,
        });
    }

    /**
     * **`regions` rendered where they are**, at `tap`: a region per track over
     * the span they cover, above them, and they muted (Edit > Render in
     * place...).
     */
    async renderInPlace(regions: Iterable<Region | number>, options: { tap?: string } = {}): Promise<Record<string, any>> {
        return this.render({
            scope: "regions",
            tap: options.tap ?? "clip",
            destination: "in_place",
            originals: "muted",
            regions,
        });
    }

    /** **`regions` made one per track**, as their boxes sound, in their place (Edit > Glue). */
    async glue(regions: Iterable<Region | number>): Promise<Record<string, any>> {
        return this.render({
            scope: "regions",
            tap: "clip",
            destination: "in_place",
            originals: "removed",
            regions,
        });
    }

    /**
     * **`track` played from a render of itself**, after its effects and before
     * its fader, from the start and `tail` seconds past its end (the
     * multitrack's where it has an effect or notes, which ring on past its
     * last region): its regions
     * and its effects are kept as they are, and are what {@link unfreeze}
     * plays again. A group or a folder freezes every track it holds that plays
     * something and is not frozen, its own effects and fader staying live. A
     * track's menu's *Freeze*. One entry of the history.
     */
    async freeze(track: Track, options: { tail?: number } = {}): Promise<Record<string, any>> {
        return { ...((await this.actFollowed("freeze", { track: track.ident, tail: Number(options.tail ?? 0) })) ?? {}) };
    }

    /**
     * **`track` played from its regions and its effects again**, or every
     * frozen track a group or a folder holds; the render is forgotten. A
     * track's menu's *Unfreeze*. One entry of the history.
     */
    async unfreeze(track: Track): Promise<Record<string, any>> {
        return { ...((await this.actFollowed("unfreeze", { track: track.ident })) ?? {}) };
    }

    /**
     * **`processes` applied to `region` offline**: the list of effects
     * ({@link Effect}) rendered over the source it read before its first
     * process, a second past each edge for what an edit reveals, and the
     * region then reading the render. Its list is {@link Region.processes}; a
     * list changed in the middle renders it again from that source, and an
     * empty list puts the source back. In the window, the effects' panel's
     * chain of the box's processes. One entry of the history.
     */
    async process(region: Region, processes: Iterable<Effect | string>): Promise<Record<string, any>> {
        const listed = [...processes].map((p) => (p instanceof Effect ? p : new Effect(String(p))));
        return {
            ...((await this.actFollowed("process", { region: region.ident, processes: writeChain(listed) })) ?? {}),
        };
    }

    /**
     * **`region`'s processes forgotten**: it keeps reading their render, with
     * nothing under it to render them again from. One entry of the history.
     */
    async clearProcesses(region: Region): Promise<Record<string, any>> {
        return { ...((await this.actFollowed("clear_processes", { region: region.ident })) ?? {}) };
    }

    // ---- the timeline: tracks' axes and inputs, templates, snapshots,
    // sections, trims, curve regions and comping ----

    /** **One of the window's timeline verbs**, with what it acts on named; what the hand holds where nothing is. */
    private timelineVerb(verb: string, args: Record<string, unknown> = {}): Promise<boolean> {
        return this.verbWith(verb, args);
    }

    /**
     * **The axis `tracks`' regions are fixed on** when the tempo map changes,
     * each that states none of its own: `"time"`, `"beats"` or `"stretched"`
     * (Track > Timebase); the tracks of the boxes held when none are named.
     * One edit.
     */
    trackTimebase(base: "time" | "beats" | "stretched", tracks?: Iterable<Track>): Promise<boolean> {
        return this.timelineVerb(`track_timebase_${base}`, { tracks: tracks === undefined ? undefined : ids(tracks) });
    }

    /** **The device inputs `track` records**, counted from zero (Track > Record inputs..., which counts from one). One edit. */
    recordInputs(track: Track, inputs: Iterable<number>): Promise<boolean> {
        return this.timelineVerb("record_inputs", { track: track.ident, inputs: [...inputs].map((i) => Math.trunc(i)) });
    }

    /**
     * **The MIDI input `track` records and is heard from**, by its name
     * (`GuiHost.midiInputs`), or every one when `name` is not given
     * (Track > MIDI input). One edit.
     */
    midiInput(track: Track, name?: string): Promise<boolean> {
        return this.timelineVerb("midi_input", { track: track.ident, input: name ?? "" });
    }

    /**
     * **The MIDI output `track`'s notes go out of**, by its name
     * (`GuiHost.midiOutputs`), in place of its instrument, or the instrument
     * again when `name` is not given (Track > MIDI output). What comes in at
     * the track's input goes out of it too while the track is monitored. One
     * edit.
     */
    midiOutput(track: Track, name?: string): Promise<boolean> {
        return this.timelineVerb("midi_output", { track: track.ident, output: name ?? "" });
    }

    /** **Keep `track` from being recorded on**, or not; the other state when `safe` is not given. One edit. */
    recordSafe(track: Track, safe?: boolean): Promise<boolean> {
        return this.timelineVerb("record_safe", { track: track.ident, on: safe });
    }

    /**
     * **Whether `track`'s input is heard**, through its level and pan: `"off"`,
     * `"auto"` (while the track is armed and does not play what it holds) or
     * `"on"`; the next of them when `way` is not given. One edit.
     */
    monitor(track: Track, way?: "off" | "auto" | "on"): Promise<boolean> {
        return this.timelineVerb("monitor", { track: track.ident, monitor: way });
    }

    /**
     * **What the curves of `tracks` do while the transport rolls**: `"off"`,
     * `"read"`, `"touch"`, `"latch"`, `"write"` or `"trim"` (Track >
     * Automation). In the modes that write, a hand on a control a curve moves
     * writes into it as it plays. One edit.
     */
    automationMode(
        mode: "off" | "read" | "touch" | "latch" | "write" | "trim",
        tracks?: Iterable<Track>,
    ): Promise<boolean> {
        return this.timelineVerb(`automation_${mode}`, { tracks: tracks === undefined ? undefined : ids(tracks) });
    }

    /** **`track` saved as a template** at `path`: its strip, effects, routing and, with `curves`, its curves, with nothing placed. No edit. */
    saveTemplate(track: Track, path: string, options: { curves?: boolean } = {}): Promise<boolean> {
        return this.timelineVerb("save_template", {
            track: track.ident,
            path: this.sent(path),
            curves: options.curves ?? true,
        });
    }

    /** **A new track made from the template at `path`**, after the track `after` (at the end when none), named `name`; the buses it names found by name or added. One edit. */
    addFromTemplate(path: string, options: { after?: Track; name?: string } = {}): Promise<boolean> {
        return this.timelineVerb("add_from_template", {
            path: this.sent(path),
            name: options.name,
            tracks: options.after === undefined ? undefined : [options.after.ident],
        });
    }

    /** **A mix snapshot of the strips as they are**, named `name` (Track > Snapshots). One edit; read in `Multitrack.snapshots`. */
    takeSnapshot(name?: string): Promise<boolean> {
        return this.timelineVerb("take_snapshot", { name });
    }

    /**
     * **`snapshot` recalled** (the last when none): the strips set back as it
     * holds them, only `attributes` when named (`"level"`, `"pan"`, `"width"`,
     * `"mute"`, `"solo"`, `"sends"`, `"effects"`). One edit.
     */
    recallSnapshot(snapshot?: MixSnapshot | number, attributes?: Iterable<string>): Promise<boolean> {
        return this.timelineVerb("recall_snapshot", {
            snapshot: snapshot === undefined ? undefined : idOf(snapshot),
            attributes: attributes === undefined ? undefined : [...attributes],
        });
    }

    /** **`snapshot` removed** from the multitrack's. One edit. */
    removeSnapshot(snapshot: MixSnapshot | number): Promise<boolean> {
        return this.timelineVerb("remove_snapshot", { snapshot: idOf(snapshot) });
    }

    /** **A section** from `start` to `end` seconds, or over the selection, named `name` (Track > Sections). One edit. */
    addSection(start?: number, end?: number, name?: string): Promise<boolean> {
        return this.timelineVerb("add_section", { start, end, name });
    }

    /**
     * **`section` copied to `to`** (the position cursor when none) **with
     * everything it covers**: time opened there on every lane, the regions,
     * curves and markers of its span written in. One edit.
     */
    copySection(section: Section | number, to?: number): Promise<boolean> {
        return this.timelineVerb("copy_section", { section: idOf(section), to });
    }

    /** **`section` deleted with everything it covers**, the gap closed on every lane. One edit. */
    deleteSection(section: Section | number): Promise<boolean> {
        return this.timelineVerb("delete_section", { section: idOf(section) });
    }

    /** **The chain**: the sections, in the order they play, a section as many times as it is listed. One edit. */
    setChain(sections: Iterable<Section | number>): Promise<boolean> {
        return this.timelineVerb("set_chain", { chain: [...sections].map(idOf) });
    }

    /**
     * Switch whether the transport plays the chain: a play over no selection
     * then goes through the sections it lists, in its order and over the
     * timeline as it is, and starts over at the end with the loop on -- the
     * window's `play_chain`. It is no edit (`flattenChain` is), and a render is
     * of the timeline. With no chain to play it is refused, an error that says so.
     */
    playChain(): Promise<boolean> {
        return this.verb("play_chain");
    }

    /** **The chain made the timeline**: each section it lists, with what it covers, one after another from the start. One edit. */
    flattenChain(): Promise<boolean> {
        return this.timelineVerb("flatten_chain");
    }

    /**
     * **`curve` turned on or off** (an {@link Automation} of a track, a box or the master): off, it stays where it
     * is, drawn and edited, and drives nothing, so what it targets plays its own value. With no `enabled`, the other
     * state. One edit.
     */
    enableCurve(curve: Automation, enabled?: boolean): Promise<boolean> {
        return this.timelineVerb("curve_enable", enabled === undefined ? { curve: curve.id } : { curve: curve.id, enabled });
    }

    /**
     * **Arm** `curve` (a track's {@link Automation}), or let it go; the other
     * state when `on` is not given. While the multitrack plays, a hand on what
     * an armed curve moves writes into it. The window's state, apart from
     * {@link MultitrackEditor.arm}, which is what a recording writes on.
     * Arming turns the curve on, and gives one with no points the line it
     * rests at.
     */
    armCurve(curve: Automation, on?: boolean): Promise<boolean> {
        return this.timelineVerb("curve_arm", { curve: curve.id, on });
    }

    /**
     * **The curves a hand on their control writes into**, as the
     * {@link Automation} of each: those armed, and every one of a track whose
     * automation mode writes.
     */
    async curvesArmed(): Promise<Automation[]> {
        const ids = new Set(((await this.coreCall("recording")).curves_armed as number[] | undefined) ?? []);
        if (this.multitrack === null) return [];
        return [...this.multitrack.tracks].flatMap((t) => [...t.automation]).filter((c) => ids.has(c.id));
    }

    /** **`curve` removed**, with its points and its regions: what it targeted plays its own value again. One edit. */
    removeCurve(curve: Automation): Promise<boolean> {
        return this.timelineVerb("curve_remove", { curve: curve.id });
    }

    /** **A trim curve over `curve`** (a track's {@link Automation}): a second curve on its port, added to it. One edit. */
    addTrim(curve: Automation): Promise<boolean> {
        return this.timelineVerb("add_trim", { curve: curve.id });
    }

    /** **The trim `curve` folded into the curve it trims**, and taken away. One edit. */
    coalesceTrims(curve: Automation): Promise<boolean> {
        return this.timelineVerb("coalesce_trims", { curve: curve.id });
    }

    /** **A curve region over `start` to `end` of `curve`**: the span made an object; nothing heard changes. One edit. */
    makeCurveRegion(curve: Automation, start: number, end: number): Promise<boolean> {
        return this.timelineVerb("make_curve_region", { curve: curve.id, start, end });
    }

    /** **Curve regions copied to `to`**, on their curve or on `into`: their points written there, each copy independent. One edit. */
    copyCurveRegions(
        regions: Iterable<CurveRegion | number>,
        to: number,
        options: { into?: Automation } = {},
    ): Promise<boolean> {
        return this.timelineVerb("copy_curve_regions", {
            regions: [...regions].map(idOf),
            to,
            into: options.into?.id,
        });
    }

    /** **Curve regions linked**: the hand's edit of the points in one reaches the others. One edit. */
    linkCurveRegions(regions: Iterable<CurveRegion | number>): Promise<boolean> {
        return this.timelineVerb("link_curve_regions", { regions: [...regions].map(idOf) });
    }

    /** **Curve regions made independent.** One edit. */
    unlinkCurveRegions(regions: Iterable<CurveRegion | number>): Promise<boolean> {
        return this.timelineVerb("unlink_curve_regions", { regions: [...regions].map(idOf) });
    }

    /** **Curve regions dissolved**: the regions go, their points stay the curve's. One edit. */
    dissolveCurveRegions(regions: Iterable<CurveRegion | number>): Promise<boolean> {
        return this.timelineVerb("dissolve_curve_regions", { regions: [...regions].map(idOf) });
    }

    /**
     * **`start` to `end` of take lane `lane` promoted into its track's comp**,
     * the lane that plays: what the comp holds there taken out, the lane's
     * regions there written in. One edit.
     */
    promote(lane: TakeLane, start: number, end: number): Promise<boolean> {
        return this.timelineVerb("promote", { lane: lane.ident, start, end });
    }

    /** **Take lane `lane` made the one its track plays** (from the menu, the next lane of the track held). One edit. */
    playLane(lane: TakeLane): Promise<boolean> {
        return this.timelineVerb("play_lane", { lane: lane.ident });
    }

    /**
     * **A box of the comp read from its next alternate**: the span of
     * `region` (the box held when none) promoted from the next take lane that
     * holds a region over the same span, so repeated calls cycle through the
     * takes of that span (Track > Take lanes > Next alternate). One edit.
     */
    nextAlternate(region?: Region): Promise<boolean> {
        return this.timelineVerb("next_alternate", { regions: region === undefined ? undefined : [region.ident] });
    }

    /** **The comp's seam at `at` moved to `to`**: the region that ends there and the one that begins there, each reading on from its source. One edit. */
    moveSeam(track: Track, at: number, to: number): Promise<boolean> {
        return this.timelineVerb("move_seam", { track: track.ident, at, to });
    }

    /** **`track`'s other take lanes made tracks of their own**, under it. One edit. */
    explodeLanes(track: Track): Promise<boolean> {
        return this.timelineVerb("explode_lanes", { track: track.ident });
    }

    /** **`tracks` collapsed into the first's take lanes**, the others gone. One edit. */
    collapseTracks(tracks: Iterable<Track>): Promise<boolean> {
        return this.timelineVerb("collapse_tracks", { tracks: ids(tracks) });
    }

    /** **`track`'s take lanes but the one it plays, gone.** One edit. */
    cropToComp(track: Track): Promise<boolean> {
        return this.timelineVerb("crop_to_comp", { track: track.ident });
    }

    /**
     * **Show** `track`'s **take lanes as rows under it, or hide them**; the
     * other state when `shown` is not given. With no `track`, the tracks of
     * the boxes held, else every track that holds a lane it does not play,
     * as Track > Take lanes > Show/Hide take lanes does. A link that
     * shares its lanes shown brings its members. The window's state, so no
     * edit; a track of one lane is refused.
     */
    showLanes(track?: Track, shown?: boolean): Promise<boolean> {
        return this.timelineVerb("show_lanes", { track: track?.ident, shown });
    }

    /**
     * **The tracks whose take lanes this window shows** as rows, as the
     * {@link Track} of each, in the multitrack's order.
     */
    async lanesShown(): Promise<Track[]> {
        const ids = new Set(((await this.coreCall("lanes")).lanes_shown as number[] | undefined) ?? []);
        if (this.multitrack === null) return [];
        return [...this.multitrack.tracks].filter((t) => ids.has(t.ident));
    }
}

/** The arguments of a group or a folder made over `tracks`, or beside a track. */
function besideArgs(
    tracks: Iterable<Track> | undefined,
    options: { name?: string; beside?: Track; below?: boolean },
): Record<string, unknown> {
    return {
        tracks: tracks === undefined ? undefined : [...tracks].map((t) => t.ident),
        name: options.name,
        beside: options.beside?.ident,
        below: options.beside === undefined ? undefined : (options.below ?? false),
    };
}

/** An object's id, or a number taken as one. */
function idOf(item: { id: number } | number): number {
    return typeof item === "number" ? item : item.id;
}

/** Tracks or regions as the ids a render names them by. */
function ids(items: Iterable<Track | Region | number> | undefined): number[] {
    return [...(items ?? [])].map((item) => (typeof item === "number" ? Math.trunc(item) : item.ident));
}

// The marking and the counting surfaces, merged so `editor.selected()` types as its own. A line
// comment: a doc comment here would be shown with the class's own.
export interface MultitrackEditor extends Marking<Region[], Iterable<Region>>, Counting {}
marking(MultitrackEditor);
counting(MultitrackEditor);

/** Whether `structure` is a {@link Multitrack}. */
export function isMultitrack(structure: unknown): structure is Multitrack {
    return structure instanceof Multitrack;
}

/** **What holds a chain**: the master, a track or a region. */
export type ChainOwner = "master" | Track | Region;

/** A section of a strip of the mixer, behind an icon of its first line. */
export type StripSection = "input" | "effects" | "sends";

/** A chain's owner as the window names it. */
function chainOwner(owner: ChainOwner): unknown {
    if (owner === "master") return "master";
    if (owner instanceof Track) return { track: owner.ident };
    return { region: owner.ident };
}
