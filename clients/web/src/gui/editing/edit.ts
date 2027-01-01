/**
 * `edit(x)` and `openApp(x)`: the verbs, and what they open.
 *
 * **`edit` opens the view; `openApp` opens the application.** `edit(x)` shows
 * what is edited -- the multitrack, the page, the roll, the take, the curve --
 * with none of its application's chrome: no menu bar, no toolbar, no status
 * line, the keys kept. In a dock it is a panel beside the code, and the code
 * goes on working with the structure, which is the edited one. `openApp(x)`
 * opens the application over it, chrome and all, which in a dock is a page of
 * its own with its menu in the dock's bar; `openApp(null, { app: "multitrack" })`
 * opens one over nothing. Both answer the same handle.
 *
 * One call over the fundamental structures -- a buffer's samples, a break-point
 * curve, a timeline of events, and a **multitrack** -- each of which is an
 * {@link Editor} with its own domain and its own view and nothing else. It
 * dispatches on **what the structure is** rather than on a keyword, because that
 * is the question a caller has already answered by holding one.
 *
 * **A multitrack is the multitrack application's**, as a sound file is the
 * audio editor's: the GUI host opens it, over a saved multitrack's file or over
 * a `Multitrack` handed to it whole (an untitled multitrack), and this page is
 * its handler ({@link MultitrackEditor}). The page's multitrack is the
 * window's while it is open.
 *
 * **A second call over a structure hands back the editor already open on it**
 * (of the same kind, and -- for a roll -- over the same axis), with its window
 * as it is: a view names its widgets by what they draw, so a second window of
 * one role over one structure would ask for the same widgets as the first and
 * draw on them. Views of different roles over one structure are separate
 * windows and **one stack** -- a roll in hertz beside one in MIDI notes --
 * since the editing context is the data's ({@link Editing}), so an undo in
 * either updates both. That is not a feature of this verb -- it is what asking
 * the data for its history means, and `edit` inherits it for free.
 *
 * @module
 */

import { samePath } from "../../base/files.ts";
import type { Application } from "./application.ts";
import { Editing } from "../../document/history.ts";
import type { Editor } from "./editor.ts";
import type { GuiHost, Stage } from "../host.ts";
import { NotesEditor, isEvents } from "./events.ts";
import { Timeline } from "../../seq/timeline.ts";
import { EventSequence } from "../../seq/sequence.ts";
import { MultitrackEditor, isMultitrack } from "./multitrack.ts";
import type { Server } from "../../defs/server/index.ts";
import { PointsEditor, isCurve } from "./points.ts";
import type { EditableCurve, PointsEditorOptions } from "./points.ts";
import type { GenericEditorOptions } from "./editor.ts";
import { AudioEditor } from "./audio.ts";
import { Multitrack } from "../../document.ts";
import { MultitrackFile } from "./multitrack-file.ts";
import { SoundFile } from "../../soundfile.ts";
import { ScoreEditor, isScore } from "./score.ts";
import type { Score } from "../../notation/engraver.ts";
import type { Interpretation, Transcription } from "../../notation/sheet.ts";
import { main } from "../../base/main.ts";
import { resolveServer } from "../../defs/wire.ts";
import { Node } from "../../defs/node.ts";
import { NodeEditor } from "./controls.ts";

/** What `edit` passes on to whichever editor the structure asks for. */
export interface EditOptions {
    /**
     * The engine's rate, which fixes the data<->view bridge. A sound file
     * needs none; anything else takes the ambient server's nominal rate --
     * the current session's, else the default session's, as a play resolves
     * its server -- and 48 kHz with no server anywhere.
     */
    sampleRate?: number;
    title?: string;
    /** A sound file's: what the audio editor's picture measures, innermost last. */
    layers?: readonly unknown[];
    width?: number;
    height?: number;
    baseId?: number;
    /**
     * Widgets of the page's own, appended to the editor's window and resolved
     * by name on its `window`.
     */
    extra?: GenericEditorOptions<never>["extra"];
    /**
     * Whether the window carries the application's chrome: `false` for
     * `edit`, the view alone, and `true` for {@link openApp}, which a caller
     * of `edit` leaves alone ({@link GenericEditorOptions.chrome}).
     */
    chrome?: boolean;
    /**
     * An editing context the caller already has, for a view that joins one --
     * which is what makes a composed window undo across several structures in
     * one order.
     */
    context?: Editing | null;
    /**
     * An {@link Application} the caller already has, for an editor that joins a
     * window set -- one host, one widget-id space, one undo walk. Its own
     * {@link Echo} stays its own, since a conversation's floor is one view's.
     */
    app?: Application | null;
    /** The host to open on. Absent: the ambient one, booted if it has to be. */
    host?: GuiHost;
    /**
     * **A timeline's own**, ignored by every other structure: the beat its
     * render stops at, for one that does not end on its own. A timeline is
     * opened by rendering it into an `EventSequence`, which the editor's
     * `sequence` then holds; the timeline is not changed.
     */
    until?: number;
    /**
     * **A sequence's own** (or a timeline's, rendered into one), ignored by
     * every other structure: the roll's vertical axis, `"midi"` or `"hz"`
     * ({@link NotesEditor}).
     */
    yAxis?: "midi" | "hz";
    /**
     * **A sequence's own**, as `yAxis` is: a roll that paints what is played
     * (`NotesEditorOptions.midiIn`).
     */
    midiIn?: boolean;
    /**
     * `false` for a roll or a page a hand may look at and not edit
     * (`NotesEditorOptions.editable`, {@link ScoreEditorOptions.editable}).
     */
    editable?: boolean;
    /**
     * **The presentation of a structure that has several.** A sequence is
     * edited as a `"roll"`, its default, or as a `"score"` -- the page it is
     * read into, in the score editor, where an edit changes in the sequence
     * only what it changed on the page and is one undo order with a roll over
     * the same sequence ({@link ScoreEditor.over}). There it also takes the
     * transcription's keys, which say how the sequence is read where its
     * events do not (`meter`, `key`, `clef`, `beatUnit`, `division`,
     * `tuplets`, `voices`, `dynamics`), and `interp`.
     */
    view?: "roll" | "score";
    meter?: Transcription["meter"];
    key?: Transcription["key"];
    clef?: Transcription["clef"];
    beatUnit?: Transcription["beatUnit"];
    division?: Transcription["division"];
    tuplets?: Transcription["tuplets"];
    voices?: Transcription["voices"];
    dynamics?: Transcription["dynamics"];
    interp?: Interpretation;
    /** The element the window's canvas takes the box of. Absent: one of its own. */
    stage?: Stage | null;
    /**
     * `false` to build the editor without opening it -- for a caller that wants
     * to inspect the picture, join a context, or hand the editor to a window it
     * is composing.
     */
    open?: boolean;
    /**
     * **A curve's own four**, ignored by every other structure (a curve's
     * view is no application's, and has no chrome whatever `chrome` says): the ranges its
     * values (`min`/`max`) and its times (`start`/`end`) are kept in, each
     * pair both or neither ({@link PointsEditorOptions}).
     */
    min?: PointsEditorOptions["min"];
    max?: PointsEditorOptions["max"];
    start?: PointsEditorOptions["start"];
    end?: PointsEditorOptions["end"];
}

/**
 * The presentation `view` asks for among `views`, the first of which is the
 * structure's default.
 */
function viewOf<V extends string>(view: string | undefined, views: readonly V[]): V {
    const asked = (view ?? views[0]) as V;
    if (!views.includes(asked)) {
        throw new RangeError(
            `no view "${asked}" of this structure: it is edited as ` +
                views.map((name) => `"${name}"`).join(" or "),
        );
    }
    return asked;
}

/** Builds the editor `structure` asks for, without opening it. */
async function editorFor(structure: unknown, options: EditOptions): Promise<Editor<never> | NotesEditor | ScoreEditor> {
    const {
        sampleRate = 0, host: _h, stage: _s, open: _o, min, max, start, end, view,
        meter, key, clef, beatUnit, division, tuplets, voices, dynamics, interp,
        layers: _layers, ...rest
    } = options;
    if (isBuffer(structure)) {
        throw new TypeError(
            "the audio editor edits sound files, and a buffer is loaded on a server it does " +
                "not reach: write it to a file (`buffer.write(path)`) and edit that",
        );
    }
    if (isCurve(structure)) {
        return new PointsEditor(structure, {
            sampleRate,
            min,
            max,
            start,
            end,
            ...rest,
        }) as unknown as Editor<never>;
    }
    if (isEvents(structure) && !(structure instanceof Timeline)) {
        // **A sequence has two presentations**, and `view` chooses: the roll,
        // which is its default, or its page -- the score it is read into,
        // where an edit changes in the sequence only what it changed there.
        const { title, width, height, chrome, value, editable, yAxis, midiIn } = rest as Record<string, any>;
        const window = { title, width, height, chrome };
        if (viewOf(view, ["roll", "score"] as const) === "score") {
            return ScoreEditor.over(structure, {
                ...window, value, editable,
                meter, key, clef, beatUnit, division, tuplets, voices, dynamics, interp,
            });
        }
        return new NotesEditor(structure, { ...window, editable, yAxis, midiIn });
    }
    if (isScore(structure)) {
        viewOf(view, ["score"] as const);
        const { title, width, height, chrome, value, editable } = rest as Record<string, any>;
        return new ScoreEditor(structure, { title, width, height, chrome, value, editable });
    }
    throw new TypeError(
        `nothing edits a ${(structure as object)?.constructor?.name ?? typeof structure}: ` +
            "`edit` opens a SoundFile (its samples), an Automation (its curve), an " +
            "EventSequence or a Timeline (its notes), a Multitrack or a MultitrackFile (the " +
            "multitrack editor) or a Score (its page).",
    );
}

/**
 * Opens `structure` in an editor of its own kind: a `SoundFile` (in the
 * audio editor, the GUI host's application, answered by its handler, an
 * {@link AudioEditor}; a WAV, RF64 or W64 file on disk), an
 * `Automation` (its curve), a `Timeline` (its notes), a saved
 * `MultitrackFile` (in the multitrack editor, the GUI host's application, over
 * the file: {@link MultitrackEditor}), a `Multitrack` (in the same editor,
 * untitled: its first save names its file) or a `Score` (a symbolic score, on its page, in place), or a
 * running `Node`, whose def's controls open in a generic editor
 * ({@link NodeEditor}; it takes `title`, `host` and `stage` only) -- and
 * answers the open editor: the one already open over `structure`, when there
 * is one of its kind (and, for a roll, over the same axis), in which case
 * nothing is opened and the options of this call are not applied.
 *
 * **It opens.** The window is up and listening when this resolves, so the
 * structure the caller already holds is the edited one from that moment: read
 * it whenever, and it says what the hand has left there. `{ open: false }`
 * builds the editor without a window, for a caller composing one.
 *
 * Async where the reference client's `edit` is not, for the reason `plot` and
 * `View.open` are: resolving the ambient host may have to boot it. The verb, the
 * dispatch and what comes back are the same.
 *
 * Throws for something none of the three domains reads, naming what they are --
 * an unopenable structure is a question about the data, and answering it with a
 * bare failure teaches nothing.
 */
export async function edit(structure: SoundFile, options?: EditOptions): Promise<AudioEditor>;
export async function edit(structure: MultitrackFile | Multitrack, options?: EditOptions): Promise<MultitrackEditor>;
export async function edit(structure: EventSequence | Timeline, options: EditOptions & { view?: "roll" }): Promise<NotesEditor>;
export async function edit(structure: Score, options?: EditOptions): Promise<ScoreEditor>;
export async function edit(structure: EditableCurve, options?: EditOptions): Promise<PointsEditor>;
export async function edit(structure: Node, options?: EditOptions): Promise<NodeEditor>;
export async function edit(structure: unknown, options?: EditOptions): Promise<any>;
export async function edit(
    structure: unknown,
    options: EditOptions = {},
): Promise<
    Editor<never> | NodeEditor | AudioEditor | MultitrackEditor | NotesEditor | ScoreEditor | PointsEditor
> {
    if (structure instanceof Node) return nodeEditor(structure, options);
    // **the view alone**, unless the caller (`openApp`) asks for the chrome
    options = { ...options, chrome: options.chrome ?? false };
    if (structure instanceof SoundFile) return audioEditor(structure, options);
    if (structure instanceof MultitrackFile || isMultitrack(structure)) {
        return multitrackEditor(structure, options);
    }
    // **A timeline is rendered, and the roll edits what it produced**: the
    // events, as concrete data in the timeline's beats with its map. The
    // timeline itself is code and is left as it was; the sequence is the
    // editor's `sequence`.
    if (options.open !== false) {
        const already = alreadyOpen(structure, options);
        if (already !== null) return already;
    }
    const { until, ...rest } = options;
    const opened = structure instanceof Timeline ? await structure.renderEvents(until) : structure;
    // A curve takes the ambient server's rate; what the host's applications
    // open has an engine of its own.
    if (!rest.sampleRate && isCurve(opened)) {
        rest.sampleRate = await ambientRate();
    }
    const editor = await editorFor(opened, rest);
    if (options.open !== false) {
        await editor.open(options.host, { stage: options.stage });
        if (editor instanceof NotesEditor || editor instanceof ScoreEditor) openHosted.push(editor);
    }
    return editor;
}

/** The rolls and the pages this page opened, which a second `edit` of the same structure finds. */
const openHosted: (NotesEditor | ScoreEditor)[] = [];

/** The audio editors this page opened, which a second `edit` of the same file finds. */
const openAudio: AudioEditor[] = [];

/**
 * **The audio editor over `file`**: the one already open over it, on the same
 * host when one is named, or a new one. The file is the application's,
 * opened by the host in a window of its own, and this is its handler.
 */
async function audioEditor(file: SoundFile, options: EditOptions): Promise<AudioEditor> {
    for (let i = openAudio.length - 1; i >= 0; i--) if (openAudio[i]!.closed) openAudio.splice(i, 1);
    if (options.open !== false) {
        const current = openAudio.find((editor) =>
            samePath(editor.opening?.path, file.path) &&
            editor.chrome === (options.chrome ?? true) &&
            (options.host === undefined || editor.host === options.host));
        if (current !== undefined) return current;
    }
    const editor = new AudioEditor(file, {
        title: options.title, layers: options.layers, chrome: options.chrome,
    });
    if (options.open !== false) {
        await editor.open(options.host, { stage: options.stage });
        openAudio.push(editor);
    }
    return editor;
}

/** The multitracks this page opened, which a second `edit` of the same file, or of the same multitrack, finds. */
const openMultitracks: MultitrackEditor[] = [];

/**
 * **The multitrack editor over `structure`**, a file or a multitrack handed
 * over whole (an untitled one): the one already open over it, on the same host
 * when one is named, or a new one. The editor is the host's application, in a
 * window of its own, and this is its handler.
 */
async function multitrackEditor(
    structure: MultitrackFile | Multitrack,
    options: EditOptions,
): Promise<MultitrackEditor> {
    for (let i = openMultitracks.length - 1; i >= 0; i--) {
        if (openMultitracks[i]!.closed) openMultitracks.splice(i, 1);
    }
    if (options.open !== false) {
        const current = openMultitracks.find((editor) =>
            (editor.multitrack === structure ||
                (structure instanceof MultitrackFile && samePath(editor.path, structure.path))) &&
            editor.chrome === (options.chrome ?? true) &&
            (options.host === undefined || editor.host === options.host));
        if (current !== undefined) return current;
    }
    const editor = new MultitrackEditor(structure, { title: options.title, chrome: options.chrome });
    if (options.open !== false) {
        await editor.open(options.host, { stage: options.stage });
        openMultitracks.push(editor);
    }
    return editor;
}

/** Whether `structure` is a server buffer, which the audio editor no longer opens. */
function isBuffer(structure: unknown): boolean {
    return typeof structure === "object" && structure !== null &&
        "bufnum" in structure && "setSamples" in structure;
}

/**
 * The node editors open, by server and node id: a running node's controls are
 * the server's and not a structure with an editing context, so the editor
 * already open over one is found here rather than among a context's views.
 */
const openNodes = new Map<object, Map<number, NodeEditor>>();

/**
 * The generic editor of `node`: the one already open over it, on the same host
 * when one is named, or a new one.
 */
async function nodeEditor(node: Node, options: EditOptions): Promise<NodeEditor> {
    const server = resolveServer(node.server);
    const open = openNodes.get(server) ?? new Map<number, NodeEditor>();
    openNodes.set(server, open);
    for (const [id, editor] of open) if (editor.closed) open.delete(id);
    const current = open.get(node.id);
    if (
        options.open !== false && current !== undefined &&
        (options.host === undefined || current.host === options.host)
    ) {
        return current;
    }
    const editor = new NodeEditor(node, { title: options.title });
    if (options.open !== false) {
        await editor.open(options.host, { stage: options.stage });
        open.set(node.id, editor);
    }
    return editor;
}

/**
 * **The editor already open over `structure`** that this call would open
 * again -- the same kind, the same structure, the same axis for a roll, on the
 * same host when one is named -- or `null`.
 *
 * Found among the views of the structure's editing context, since every
 * editor attaches there when it opens. A timeline is rendered into a new
 * sequence by each call, so it never finds one.
 */
function alreadyOpen(structure: unknown, options: EditOptions): Editor<never> | NotesEditor | ScoreEditor | null {
    if (structure instanceof Timeline) return null;
    if (isEvents(structure) || isScore(structure)) {
        for (let i = openHosted.length - 1; i >= 0; i--) if (openHosted[i]!.closed) openHosted.splice(i, 1);
        // a sequence's page is the score editor's, over that sequence
        const page = isScore(structure) || options.view === "score";
        const axis = options.yAxis ?? "midi";
        return openHosted.find((editor) =>
            editor.structure === structure &&
            (editor instanceof ScoreEditor) === page &&
            (page || (editor as NotesEditor).yAxis === axis) &&
            editor.chrome === (options.chrome ?? true) &&
            (options.host === undefined || editor.host === options.host)) ?? null;
    }
    if (!isCurve(structure)) return null;
    const context = options.context ?? Editing.of(structure as object);
    for (const view of context.views()) {
        if (
            view instanceof PointsEditor &&
            view.structure === structure &&
            view.window !== null &&
            (options.host === undefined || view.app.host === options.host)
        ) {
            return view as unknown as Editor<never>;
        }
    }
    return null;
}

/**
 * **The applications {@link openApp} opens over nothing**, by name: what each
 * opens over -- an empty sequence for the roll, no document for the score
 * editor, no file for the audio editor, a new, untitled multitrack for the
 * multitrack.
 */
export const APPS = ["multitrack", "score", "notes", "audio"] as const;

/** What {@link openApp} takes: what {@link edit} does, `app` naming an application. */
export interface OpenAppOptions extends Omit<EditOptions, "app" | "chrome"> {
    /**
     * With no structure, which application: `"multitrack"`, `"score"`,
     * `"notes"` (over an empty sequence, the editor's `structure`) or
     * `"audio"`.
     */
    app?: (typeof APPS)[number];
    /**
     * **A window open already**, by its id or as {@link appWindows} lists it,
     * which no client holds: whoever opened it -- a menu, a hand, a client
     * that let it go -- it is this page's from then on, and the editor
     * answered is its application's. Nothing of the page's is the window's:
     * what it holds is read with `read()`, and the window asks before a close
     * loses its work.
     */
    window?: number | AppWindow;
}

/** **An application's window the host holds**, as {@link appWindows} lists it. */
export interface AppWindow {
    /** The window's id, what `openApp(null, { window })` takes. */
    readonly window: number;
    /** Which application: `"audio"`, `"multitrack"`, `"notes"` or `"score"`. */
    readonly app: string;
    /** Its title, as the window says it. */
    readonly title: string;
    /** Whether a client holds it: one that does is not taken. */
    readonly held: boolean;
    /**
     * The file its document is in: a take's sound file, a multitrack's
     * multitrack, a roll's or a page's file; `null` for a document in no file
     * yet, or none.
     */
    readonly path: string | null;
}

/**
 * **The applications' windows the host holds**, whoever opened them -- this
 * page, another client, a menu or a hand -- in the order they were opened:
 * what `openApp(null, { window })` takes, where no client holds it. `host`
 * is the one to ask; with none, the ambient one, as {@link edit} resolves it.
 */
export async function appWindows(host?: GuiHost): Promise<AppWindow[]> {
    const resolved = host ?? (await (await import("../../plot.ts"))._resolveHost());
    return (await resolved.appWindows()).map((w) => ({
        window: Number(w.window),
        app: String(w.app),
        title: String(w.title),
        held: Boolean(w.held),
        path: w.path == null ? null : String(w.path),
    }));
}

/** **The editor of window `window`**, open already, taken by its id. */
async function taken(window: number, host: GuiHost | undefined, title: string | undefined): Promise<AudioEditor | MultitrackEditor | NotesEditor | ScoreEditor> {
    const resolved = host ?? (await (await import("../../plot.ts"))._resolveHost());
    const listed = (await appWindows(resolved)).find((w) => w.window === window);
    if (listed === undefined) throw new RangeError(`window ${window} holds no application`);
    const { made, keep } = appEditor(listed.app, { title: title ?? listed.title });
    await made.attach(resolved, window);
    keep();
    return made;
}

/**
 * **The editor of application `app` over nothing of the page's** -- a new
 * multitrack, no file, no document, an empty sequence for the roll -- and what
 * keeps it where a second `edit` finds it once it is open.
 */
function appEditor(app: string, options: { title?: string; chrome?: boolean; width?: number; height?: number }): {
    made: AudioEditor | MultitrackEditor | NotesEditor | ScoreEditor;
    keep: () => void;
} {
    if (app === "multitrack") {
        const made = new MultitrackEditor(null, options);
        return { made, keep: () => openMultitracks.push(made) };
    }
    if (app === "audio") {
        const made = new AudioEditor(null, options);
        return { made, keep: () => openAudio.push(made) };
    }
    const made = app === "score" ? new ScoreEditor(null, options) : new NotesEditor(new EventSequence(), options);
    return { made, keep: () => openHosted.push(made) };
}

/**
 * **Opens the application over `structure`**, chrome and all: its menu bar,
 * its toolbar, its status line. In a dock it is a page of its own, its menu
 * in the dock's bar while that page is shown. {@link edit} opens the view
 * alone.
 *
 * `structure` is what {@link edit} takes; `null` opens the application
 * `options.app` names over nothing. Answers the editor, open, as `edit`
 * answers it. Throws a `TypeError` for a running node and a curve, which have
 * no application (`edit` opens them), and a `RangeError` for an `app` that names
 * none, for both a structure and an `app`, for a `window` with either, and for
 * a `window` that holds no application or that another client holds.
 */
export async function openApp(structure: EventSequence | Timeline, options?: OpenAppOptions): Promise<NotesEditor>;
export async function openApp(structure: SoundFile, options?: OpenAppOptions): Promise<AudioEditor>;
export async function openApp(structure: MultitrackFile | Multitrack, options?: OpenAppOptions): Promise<MultitrackEditor>;
export async function openApp(structure: Score, options?: OpenAppOptions): Promise<ScoreEditor>;
export async function openApp(structure: Node, options?: OpenAppOptions): Promise<never>;
export async function openApp(structure: unknown, options?: OpenAppOptions): Promise<any>;
export async function openApp(
    structure: unknown = null,
    options: OpenAppOptions = {},
): Promise<Editor<never> | NodeEditor | AudioEditor | MultitrackEditor | NotesEditor | ScoreEditor> {
    const { app, window: taking, ...rest } = options;
    if (taking !== undefined) {
        if ((structure !== null && structure !== undefined) || app !== undefined) {
            throw new RangeError("`openApp(null, { window })` takes a window open already: its application is the window's");
        }
        return taken(typeof taking === "number" ? taking : taking.window, rest.host, rest.title);
    }
    if (structure !== null && structure !== undefined && app !== undefined) {
        throw new RangeError(
            "`openApp` opens a structure or an application, not both: " +
                "the structure says which application edits it",
        );
    }
    if (structure === null || structure === undefined) {
        if (app === undefined || !APPS.includes(app)) {
            throw new RangeError(
                `no application named ${JSON.stringify(app)}: \`openApp\` opens ` +
                    APPS.map((name) => `"${name}"`).join(", "),
            );
        }
        const sized = app === "score" || app === "notes" ? { width: rest.width, height: rest.height } : {};
        const { made, keep } = appEditor(app, { title: rest.title, chrome: true, ...sized });
        if (rest.open !== false) {
            await made.open(rest.host, { stage: rest.stage });
            keep();
        }
        return made;
    }
    if (structure instanceof Node) {
        throw new TypeError("a running node's controls have no application: `edit(node)` opens them");
    }
    if (isCurve(structure)) {
        throw new TypeError("a curve has no application: `edit(curve)` opens its view");
    }
    return edit(structure, { ...rest, chrome: true });
}

/**
 * The ambient server's nominal rate -- the current session's, else the default
 * session's -- or 48 kHz with none, the rate a window drawn with no engine is
 * laid out at.
 */
async function ambientRate(): Promise<number> {
    let server: Server;
    try {
        server = main.resolveServer();
    } catch {
        return 48_000;
    }
    return server.nominalRate();
}
