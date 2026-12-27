/**
 * **A handler of an application the GUI host holds**: what a page keeps while a
 * window of the host's has what it opened (mirrors
 * `clausters/gui/editing/hosted.py`).
 *
 * The roll and the score editor are applications of the host, as the audio
 * editor and the multitrack are: the window, what a gesture does, the history,
 * the engraver and the playback all run in the host's process
 * ({@link GuiHost.openApp}). An editor here is the page's handle: each member is
 * one call to the application ({@link GuiHost.callApp}), and what it answers is
 * read from there rather than kept here. A read is therefore a promise here where
 * the reference client's is a property.
 *
 * **The page's structure is the window's while one is open.** An
 * `EventSequence` or a `Score` keeps its identity, and a change made through it
 * is an edit of the window's, undone by its Ctrl+Z, in the order the page made
 * them. When the last window over it goes, it holds what that window left it as.
 * **Its objects answer at once from a copy this page holds**, since a call to the
 * host is a promise: the copy is brought to the window's after each of the page's
 * own changes and steps, and after what a hand does in the window, which the host
 * tells the page (`/gui_app_changed`). The reference client reads the window's at
 * every read.
 *
 * @module
 */

import { sentPath } from "../../base/files.ts";
import type { GuiHost, Stage, WindowActivity, WindowProfile } from "../host.ts";
import type { WindowHandle } from "../handle.ts";
import { WindowVerbs } from "./window_verbs.ts";

/**
 * **What a window's time ruler counts in**: bars and beats, minutes and
 * seconds, samples, or a timecode at a standard frame rate, `timecode_` and its
 * rate (`"timecode_25"`, `"timecode_29_97_drop"`) -- the name after `ruler_` of
 * the View menu's verb.
 */
export type RulerUnit = "beats" | "time" | "samples" | `timecode_${string}`;

/** What an audio editor's value ruler counts an amplitude in. */
export type AmplitudeUnit = "norm" | "percent" | "db" | "bits";

/** One leg of a page's block: the change, and the edit that puts it back. */
export interface Leg {
    forward: unknown;
    backward: unknown;
}

/** **The multitrack's transport**, as a script plays it: each verb one call to the application, in the multitrack's seconds. */
export class MultitrackTransport {
    private readonly editor: { act(verb: string, args?: Record<string, unknown>): Promise<any> };

    constructor(editor: { act(verb: string, args?: Record<string, unknown>): Promise<any> }) {
        this.editor = editor;
    }

    /** Whether the transport rolls. */
    async playing(): Promise<boolean> {
        return Boolean(await this.editor.act("playing"));
    }

    /**
     * **Roll**: over `start`..`end` seconds when both are given (and over and
     * over with `looping`), else from where it stands.
     */
    async play(start: number | null = null, end: number | null = null, { looping = false }: { looping?: boolean } = {}): Promise<this> {
        const args: Record<string, unknown> = { looping: Boolean(looping) };
        if (start !== null && end !== null) args.range = [Number(start), Number(end)];
        await this.editor.act("play", args);
        return this;
    }

    /** Hold where it is; a `play` goes on from there. */
    async pause(): Promise<this> {
        await this.editor.act("pause");
        return this;
    }

    /** Stop, and go back to `mark` seconds. */
    async stop(mark = 0): Promise<this> {
        await this.editor.act("stop", { mark: Number(mark) });
        return this;
    }

    /** Stand the transport at `at` seconds. */
    async locate(at: number): Promise<this> {
        await this.editor.act("locate", { at: Number(at) });
        return this;
    }

    /** Resolves when the transport stops, or on `timeout` seconds: whether it stopped. */
    async wait(timeout?: number): Promise<boolean> {
        const deadline = timeout === undefined ? null : Date.now() + timeout * 1000;
        while (await this.playing()) {
            if (deadline !== null && Date.now() >= deadline) return false;
            await new Promise((resolve) => setTimeout(resolve, 50));
        }
        return true;
    }
}

/**
 * **A structure while windows have it**: the editors over it, the first still
 * open answering for it.
 *
 * @internal
 */
export class Held {
    editors: HostedEditor[] = [];

    /** The editor whose window answers for the structure, or `null`. */
    live(): HostedEditor | null {
        return this.editors.find((editor) => !editor.closed) ?? null;
    }
}

/** How a hosted editor opens. */
export interface HostedEditorOptions {
    /** The window's title. */
    title?: string;
    /** Its width, in logical pixels; left out, the application's. */
    width?: number;
    /** Its height, in logical pixels; left out, the application's. */
    height?: number;
    /** `false` opens what is edited with none of the application's chrome around it, the keys kept. */
    chrome?: boolean;
}

/**
 * **The page's handle of a window the host holds**: its opening, its door, its
 * history and its closing, which every application's handler shares (the audio
 * editor, the multitrack, a roll, a page). An editor says which application it
 * is, how it opens, what is the window's once it opens, what it takes back when
 * a window goes, and how the copy this page holds follows the window's.
 */
export abstract class HostedEditor extends WindowVerbs {
    /** The window's title. */
    readonly title: string;
    /** Whether the window carries the application's chrome. */
    readonly chrome: boolean;
    /**
     * Called after any gesture that **changed the data**, in this window or
     * another over the same structure, in every application: a hand's edit
     * that renders is told once its render lands. `null` to be told nothing.
     */
    onChange: (() => void) | null = null;
    private readonly size: [number | undefined, number | undefined];
    private hostOf: GuiHost | null = null;
    private handle: WindowHandle | null = null;
    private closedHandler: (() => void) | null = null;
    private settled = true;
    /** The window let go of what this handler opened it over, which is the page's again; the window is still this handler's. @internal */
    protected released = false;
    /** The page's changes, forwarded in the order they were made. */
    private queue: Promise<unknown> = Promise.resolve();
    /** The page's changes not yet followed by the copy it holds. @internal */
    protected pending = 0;
    /**
     * **Whether the copy the page holds may differ from what the window
     * holds**, and so is read again once nothing waits: after anything but a
     * change of the page's that both took alike. @internal
     */
    protected apart = true;
    private unlisten: (() => void) | null = null;
    private depth = 0;
    /** The legs of the page's block under way, or `null` outside one. @internal */
    protected legs: Leg[] | null = null;
    private blockLabel = "edit";

    protected constructor(fallback: string, { title, width, height, chrome = true }: HostedEditorOptions) {
        super();
        this.title = title !== undefined ? String(title) : fallback;
        this.size = [width, height];
        this.chrome = Boolean(chrome);
    }

    /** Which application it is. */
    protected abstract readonly app: string;
    /**
     * Whether the page keeps what the window edits, taking its structure back
     * when the window goes ({@link HostedEditor.settle}): the window's close then
     * loses nothing and asks nothing. An editor whose window alone writes its
     * work (the audio editor's file) does not, and its window asks.
     */
    protected readonly keeps: boolean = true;
    /** What the application opens with, `beside` the window it opens next to when another already has the structure. */
    protected abstract openingOptions(beside: HostedEditor | null): Record<string, unknown>;
    /** What says who has this editor's structure. */
    protected abstract heldBy(): Held;
    /** The structure is the window's from now on. */
    protected taken(): void {}
    /** The window went, leaving `left`; with `last` it was the last over the structure, which is the page's again. */
    protected abstract settle(left: Record<string, unknown> | null, last: boolean): void;
    /** Brings the copy the page holds to the window's. */
    protected abstract catchUp(): Promise<void>;
    /** The copy the page holds may be other than what the window holds, from something that says nothing of what it left. */
    protected strayed(): void {
        this.apart = true;
    }
    /** A hand moved what the window holds. */
    protected changedByHand(): void {}

    // ---- the window ----

    /**
     * **Ask the host to open this editor's window**, on `host` or the ambient
     * one, and answer it. One already open answers the window it has. From then
     * on the structure it was opened over is the window's (the module's
     * documentation).
     */
    async open(host?: GuiHost, { stage }: { stage?: Stage | null } = {}): Promise<WindowHandle> {
        if (this.handle !== null && !this.closed) return this.handle;
        if (this.handle !== null) {
            // a window that went before its close was heard: what it left is
            // taken back first
            this.leave();
            await this.queue;
        }
        const resolved = host ?? (await (await import("../../plot.ts"))._resolveHost());
        const held = this.heldBy();
        const beside = held.live();
        if (beside !== null && beside.host !== resolved) {
            throw new RangeError("this structure is open in a window of another host: close it there first");
        }
        const options: Record<string, unknown> = { title: this.title, ...this.openingOptions(beside) };
        if (typeof options.path === "string") options.path = sentPath(options.path, resolved.connection);
        if (this.size[0] !== undefined) options.w = Math.trunc(this.size[0]);
        if (this.size[1] !== undefined) options.h = Math.trunc(this.size[1]);
        if (!this.chrome) options.chrome = false;
        if (beside !== null) options.over = beside.id;
        if (this.keeps) options.keeps = true;
        const window = await resolved.openApp(this.app, options, null, { element: stage });
        return this.hold(resolved, window);
    }

    /**
     * **The handler of a window open already**, taken by its id: one no
     * client holds, which this page holds from then on. Nothing of the page's
     * is the window's: what it holds is read ({@link HostedEditor.read}).
     *
     * @internal
     */
    async attach(host: GuiHost, window: number): Promise<WindowHandle> {
        await host.openApp(this.app, { window });
        return this.hold(host, window, false);
    }

    /**
     * **The handler of `window`** from now on, a window of `host`'s this
     * editor's application holds, opened by {@link open} or found by another
     * editor (a box's roll). The structure is the window's unless another
     * window of the page's has it already, or `take` is false.
     *
     * @internal
     */
    async hold(host: GuiHost, window: number, take = true): Promise<WindowHandle> {
        const resolved = host;
        const held = this.heldBy();
        take = take && held.live() === null;
        const { WindowHandle } = await import("../handle.ts");
        this.hostOf = resolved;
        this.handle = new WindowHandle(resolved, window, new Map());
        this.settled = false;
        this.released = false;
        this.handle.onClosed(() => this.closedNow());
        // **What a hand does in the window** is told (`/gui_app_changed`), and
        // the copy the page holds follows it after the page's own changes; **a
        // document let go of** hands this one back (`/gui_app_released`), and
        // the window goes on as this handler's, over what it holds now
        this.unlisten = resolved.onMessage((msg) => {
            if (Number(msg.args[0]) !== window) return;
            if (msg.addr === "/gui_app_changed") {
                this.changedByHand();
                this.strayed();
                this.pending += 1;
                this.queue = this.queue.then(() => this.followed()).then(() => this.onChange?.());
            } else if (msg.addr === "/gui_app_released" && msg.args.length > 1) {
                // the structure is the page's again; the window is still
                // this handler's, whose close it still hears
                this.released = true;
                this.handBack(JSON.parse(String(msg.args[1])) as Record<string, unknown>);
            }
        });
        held.editors.push(this);
        if (take) this.taken();
        this.strayed();
        this.pending += 1;
        this.queue = this.queue.then(() => this.followed());
        await this.queue;
        return this.handle;
    }

    private closedNow(): void {
        this.leave();
        this.closedHandler?.();
    }

    private leave(given: Record<string, unknown> | null = null): void {
        if (this.settled || this.handle === null) return;
        this.settled = true;
        this.unlisten?.();
        this.unlisten = null;
        // a structure the window let go of was handed back then
        if (this.released) return;
        this.handBack(given ?? ((this.hostOf as GuiHost).closedWith(this.handle.id) as Record<string, unknown> | null));
    }

    /** The structure is the page's again, holding `left`, once. */
    private handBack(left: Record<string, unknown> | null): void {
        const held = this.heldBy();
        if (!held.editors.includes(this)) return;
        held.editors = held.editors.filter((editor) => editor !== this);
        this.settle(left ?? null, held.live() === null);
    }

    /** The {@link GuiHost} it is open on, or `null`. */
    get host(): GuiHost | null {
        return this.hostOf;
    }

    /** The open window's handle, or `null`. */
    get window(): WindowHandle | null {
        return this.handle;
    }

    /** The open window's id, or `null`. */
    get id(): number | null {
        return this.handle === null ? null : this.handle.id;
    }

    /** Whether it is done with its window: the window is gone. A window that let go of what this handler opened it over is still its own. */
    get closed(): boolean {
        return this.handle === null || this.handle.closed;
    }

    /** Resolves when the window is closed, or on `timeout` seconds: `true` for the first. */
    async wait(timeout?: number): Promise<boolean> {
        if (this.handle === null) return true;
        const done = await this.handle.wait(timeout);
        if (done) this.leave();
        return done;
    }

    /** Call `handler()` when its window goes. `null` clears it. */
    onClosed(handler: (() => void) | null): this {
        this.opened();
        this.closedHandler = handler;
        return this;
    }

    /**
     * **Let go of the window, and leave it open**: the structure is the page's
     * again, holding what the window left it as, as a close leaves it, and the
     * window goes on as the host's own, with its work, asking before a close
     * loses it, until a client takes it by its id (`openApp(null, { window })`).
     * The editor is `closed` from then on.
     */
    async release(): Promise<this> {
        if (this.closed) return this;
        await this.queue;
        await (this.hostOf as GuiHost).releaseApp(this.opened().id);
        this.leave();
        return this;
    }

    /** Close the window, and what plays it, without asking: what it edits is the page's, and is left as the window has it. */
    async close(): Promise<this> {
        if (!this.closed) {
            await this.act("close");
            await this.wait(5);
        }
        this.leave();
        return this;
    }

    protected opened(): WindowHandle {
        if (this.handle === null) throw new Error(`open() the ${this.app} editor first`);
        return this.handle;
    }

    // ---- the door ----

    /** One call to the application, and its answer: after the page's changes it is behind. */
    async call(call: Record<string, unknown>, timeout: number | null = null): Promise<any> {
        await this.queue;
        const window = this.opened();
        return (this.hostOf as GuiHost).callApp(window, call, timeout);
    }

    /** One verb of the window's editor, read; it changes nothing the window draws. */
    async coreCall(verb: string, args: Record<string, unknown> = {}): Promise<Record<string, any>> {
        return ((await this.call({ member: { verb, ...args } })) ?? {}) as Record<string, any>;
    }

    /** A setting of the window's, which then redraws it. */
    protected async setting(args: Record<string, unknown>): Promise<void> {
        await this.act("set", { call: { verb: "sync", ...args } });
    }

    /** One of its readings: `transport`, `actions`, `selected` or `history`. */
    async query(name: string): Promise<Record<string, any>> {
        return ((await this.call({ query: name })) ?? {}) as Record<string, any>;
    }

    /** `path` as this window's application is told it; with no window the verb itself refuses. */
    protected sent(path: string): string {
        return this.hostOf === null ? String(path) : sentPath(path, this.hostOf.connection);
    }

    /** One action of the application, carried to its end, and its result. */
    async act(verb: string, args: Record<string, unknown> = {}): Promise<any> {
        return this.call({ do: { verb, ...args } });
    }

    /** One action asked now, ahead of what waits: what brings the copy to the window's, which the page's changes wait on. */
    protected asked(verb: string, args: Record<string, unknown> = {}): Promise<any> {
        return (this.hostOf as GuiHost).callApp(this.opened(), { do: { verb, ...args } }, null);
    }

    /**
     * A call the page made, in its order, and the copy brought to the window's
     * once nothing else waits. `alike` reads the answer for whether the window
     * now holds what the page's copy does; without it the copy is read again.
     * It is handed `null` for a call the window refused, after which the copy
     * is read again whatever it answers.
     */
    protected send(verb: string, args: Record<string, unknown>, alike?: (answer: any) => boolean): void {
        this.pending += 1;
        const host = this.hostOf as GuiHost;
        const window = this.opened();
        this.queue = this.queue
            .then(() => host.callApp(window, { do: { verb, ...args } }, null))
            .then((answer) => {
                if (alike?.(answer) !== true) this.strayed();
            }, (error: unknown) => {
                alike?.(null);
                this.strayed();
                console.warn(`clausters: the window refused a change: ${String(error)}`);
            })
            .then(() => this.followed());
    }

    /** The changes of a page's block, made already, recorded as the one entry `label`. @internal */
    protected recordLegs(legs: Leg[], label: string): void {
        this.send("handle", { label, call: { verb: "record", legs } }, () => true);
    }

    private async followed(): Promise<void> {
        this.pending -= 1;
        // a structure handed back is the page's, and follows no window
        if (this.pending > 0 || this.closed || this.released || !this.apart) return;
        this.apart = false;
        await this.catchUp();
        // a change made meanwhile left what was read unheld
        if (this.pending > 0) this.apart = true;
    }

    /** A step of the window's history, and the copy the page holds brought to it. */
    private async step(verb: string, args: Record<string, unknown> = {}): Promise<boolean> {
        return Boolean(await this.actFollowed(verb, args));
    }

    /**
     * An action that changes what the window holds, carried to its end, and
     * the copy the page holds brought to it: its answer.
     *
     * @internal
     */
    protected async actFollowed(verb: string, args: Record<string, unknown> = {}): Promise<any> {
        const answer = await this.act(verb, args);
        this.strayed();
        this.pending += 1;
        await this.followed();
        return answer;
    }

    /**
     * **One verb of the window, with what it acts on named**, as the window's
     * menu entry does it on what the hand holds; what is `undefined` is left
     * to the window. Answers whether anything changed.
     *
     * @internal
     */
    async verbWith(verb: string, args: Record<string, unknown>): Promise<boolean> {
        if (this.closed) return false;
        const named: Record<string, unknown> = {};
        for (const [key, value] of Object.entries(args)) {
            if (value !== undefined && value !== null) named[key] = value;
        }
        const answer = await this.actFollowed("event", {
            addr: "/gui_event",
            args: [this.opened().id, 0, 0, verb, named],
        });
        return Boolean(answer);
    }

    /** **The window's history**, as the page's structure reads it while the window is open. @internal */
    get history() {
        return {
            entry: <T>(label: string, run: () => T): T => {
                this.depth += 1;
                if (this.depth === 1) {
                    this.legs = [];
                    this.blockLabel = String(label);
                }
                try {
                    return run();
                } finally {
                    this.depth -= 1;
                    if (this.depth === 0) {
                        const legs = this.legs ?? [];
                        this.legs = null;
                        if (legs.length > 0 && !this.closed) this.recordLegs(legs, this.blockLabel);
                    }
                }
            },
            undo: () => this.step("undo"),
            redo: () => this.step("redo"),
            goToState: (state: number) => this.goToState(state),
            canUndo: () => this.canUndo(),
            canRedo: () => this.canRedo(),
            undoLabel: () => this.undoLabel(),
            redoLabel: () => this.redoLabel(),
            entries: () => this.historyEntries(),
            state: () => this.historyState(),
        };
    }

    // ---- its panels ----

    /**
     * **The window's panels**, by name, each with whether it is shown: the
     * audio editor's `files`, `spectrogram_settings`, `processes`,
     * `gain_envelope`, `markers` and `history`; the multitrack's `sources`,
     * `inspector`, `effects`, `arrange`, `markers`, `history`, `mixer`,
     * `routing` and `links`; the roll's `events`, `display`, `markers` and
     * `history`; the score editor's `history` and its palettes (`notes`,
     * `accidentals`, `articulations`, ...).
     */
    async panels(): Promise<Record<string, boolean>> {
        return { ...(await this.coreCall("panels")) } as Record<string, boolean>;
    }

    /**
     * **Show the panel `name`** ({@link panels}), as its View menu entry
     * does; no edit. Resolves once the window is drawn with it, and rejects
     * with a `RangeError` carrying the reason when the window has no panel by
     * that name.
     */
    showPanel(name: string): Promise<boolean> {
        return this.verb(`show_panel:${name}`);
    }

    /** **Hide the panel `name`**, as its close mark does; no edit. */
    hidePanel(name: string): Promise<boolean> {
        return this.verb(`hide_panel:${name}`);
    }

    /**
     * **Show the panel `name` if it is hidden, hide it if it is shown**: what
     * its View menu entry and its key do; no edit.
     */
    togglePanel(name: string): Promise<boolean> {
        return this.verb(`toggle_panel:${name}`);
    }

    /** Step back over the last entry of the history its window walks; whether anything moved. */
    undo(): Promise<boolean> {
        return this.step("undo");
    }

    /** Step forward again after `undo`; whether anything moved. */
    redo(): Promise<boolean> {
        return this.step("redo");
    }

    /**
     * **Goes to a state of the history**, in one step: the one after `state`
     * of its entries ({@link historyEntries}), `0` the one before them all. However
     * many entries are between, what is drawn and what sounds change once.
     * Whether anything moved.
     */
    goToState(state: number): Promise<boolean> {
        return this.step("go_to_state", { state });
    }

    /** Whether there is an edit to step back over. */
    async canUndo(): Promise<boolean> {
        return Boolean((await this.query("history")).canUndo);
    }

    /** Whether there is an undone edit to step forward into. */
    async canRedo(): Promise<boolean> {
        return Boolean((await this.query("history")).canRedo);
    }

    /** What an undo would be called, for a menu item. */
    async undoLabel(): Promise<string | null> {
        return ((await this.query("history")).undoLabel ?? null) as string | null;
    }

    /** What a redo would be called, for a menu item. */
    async redoLabel(): Promise<string | null> {
        return ((await this.query("history")).redoLabel ?? null) as string | null;
    }

    /**
     * **The entries of the history**, oldest first, by the text an undo names
     * each with; the ones undone last, until a new edit drops them.
     */
    async historyEntries(): Promise<string[]> {
        return ((await this.query("history")).entries ?? []) as string[];
    }

    /** How many of its entries are done: where {@link goToState} goes back to. */
    async historyState(): Promise<number> {
        return Number((await this.query("history")).state ?? 0);
    }

    // ---- what the window holds ----

    /**
     * **The version of what the window holds now**: its editing context's,
     * which every edit moves, a hand's or the page's, in this window or another
     * of the same context. It is the version {@link HostedEditor.read} answers
     * with, so a structure read before can be told stale.
     */
    async version(): Promise<number> {
        return Number((await this.query("version")).version ?? 0);
    }

    /**
     * **What the window holds now, whole, and its version**: `[structure,
     * version]`, read in one turn, so no edit falls between two of its parts.
     *
     * The structure is a copy, of the kind the editor edits (the multitrack's
     * `Multitrack`, a roll's `EventSequence`, a page's `Score`, or the sequence
     * it reads), whoever made it: the one this editor was opened over, one the
     * window was opened empty on, or one the hand opened in it. It is the
     * page's, and the window does not change it afterwards; `null` when the
     * window holds no document.
     */
    async read(): Promise<[unknown, number]> {
        const answer = ((await this.call({ read: {} })) ?? {}) as Record<string, unknown>;
        return [await this.readBack(answer), Number(answer.version ?? 0)];
    }

    /** The structure `held` names, as {@link HostedEditor.read} answers it. @internal */
    protected abstract readBack(held: Record<string, unknown>): Promise<unknown>;

    /** **The window's actions as they read now**, by verb. */
    actions(): Promise<Record<string, any>> {
        return this.query("actions");
    }

    /**
     * The unit the window's time ruler counts in, read off its actions: the
     * name after `ruler_` of the one checked. @internal
     */
    protected async rulerUnit(): Promise<string> {
        return this.chosen("ruler_");
    }

    /**
     * Which of the window's verbs that begin with `group` is checked: its
     * name after it. @internal
     */
    protected async chosen(group: string): Promise<string> {
        const actions = await this.actions();
        for (const [verb, reading] of Object.entries(actions)) {
            if (verb.startsWith(group) && reading?.checked) return verb.slice(group.length);
        }
        return "";
    }

    /**
     * Asks the window's ruler verb for `unit`, resolving once the window has
     * taken it; a `RangeError` for no unit the window offers. @internal
     */
    protected async chooseRuler(unit: RulerUnit): Promise<void> {
        await this.choose("ruler_", unit);
    }

    /**
     * Asks the window's verb for `unit` among those that begin with `group`,
     * a ruler's units; a `RangeError` for none it offers. @internal
     */
    protected async choose(group: string, unit: string): Promise<void> {
        const actions = await this.actions();
        if (!(`${group}${unit}` in actions)) {
            const units = Object.keys(actions)
                .filter((v) => v.startsWith(group))
                .map((v) => v.slice(group.length))
                .sort();
            throw new RangeError(`a ruler counts in one of ${JSON.stringify(units)}, not ${JSON.stringify(unit)}`);
        }
        await this.verb(`${group}${unit}`);
    }

    /** How the window's views follow the playing cursor, read off its actions. @internal */
    protected async followMode(): Promise<string> {
        const actions = await this.actions();
        for (const mode of ["off", "page", "continuous"]) {
            if (actions[`follow_${mode}`]?.checked) return mode;
        }
        return "";
    }

    /**
     * Asks the window's follow verb for `mode`, resolving once the window has
     * taken it; a `RangeError`, at once, for no mode. @internal
     */
    protected chooseFollow(mode: "off" | "page" | "continuous"): Promise<void> {
        if (mode !== "off" && mode !== "page" && mode !== "continuous") {
            throw new RangeError(`a view follows "off", "page" or "continuous", not ${JSON.stringify(mode)}`);
        }
        return this.verb(`follow_${mode}`).then(() => undefined);
    }

    /**
     * **Whether the window shows its overview**: the strip over the views with
     * everything on their time axis in small and a rectangle over the part
     * they show, which a hand drags to scroll and stretches by an edge to
     * zoom. It is the View menu's Overview, the window's own and no edit: on
     * at first in the audio editor, and off in the multitrack and the roll
     * until it is turned on. A window with no chrome has none.
     */
    async overview(): Promise<boolean> {
        return Boolean((await this.actions()).overview?.checked);
    }

    /** Sets whether the window shows its overview: no edit. */
    async setOverview(on: boolean): Promise<void> {
        if (Boolean(on) !== (await this.overview())) await this.verb("overview");
    }

    /**
     * **Whether the grid's lines are drawn** down the multitrack's tracks or
     * the roll: one where each bar starts and a fainter one at each step of
     * the grid, fewer of them the farther out the view is. It is the View
     * menu's Grid lines, the window's own and no edit; on at first. A window
     * with no grid refuses it.
     */
    async gridLines(): Promise<boolean> {
        return Boolean((await this.actions()).grid_lines?.checked);
    }

    /** Sets whether the grid's lines are drawn: no edit. */
    async setGridLines(on: boolean): Promise<void> {
        if (Boolean(on) !== (await this.gridLines())) await this.verb("grid_lines");
    }

    /** Nothing to bring in step: what a page changes is the window's already, and every window over it is redrawn when it does. */
    adopt(): void {}

    // ---- the window's verbs ----

    /**
     * Waits for the window to have taken the steps sent before: a query of
     * it, answered after them -- the host takes a script's steps on a window
     * one at a time, and on a window an application holds each once the
     * application has answered the one before and the work it started has
     * landed (`docs/gui-protocol.md`, `/gui_verb`), and what a step sent back
     * has been heard by then. No limit: an application's render takes as
     * long as the take is.
     */
    private async stepTaken(): Promise<void> {
        if (this.closed) return;
        await (this.hostOf as GuiHost).query(this.opened().id, null);
    }

    /**
     * **Perform the window's verb `name`**, as its key, its menu entry or its
     * tool would (`docs/verbs.md`). Resolves to `true` once the verb is done,
     * renders and all ({@link GuiHost.verb}), and to `false` with no window
     * open; rejects with a `RangeError` carrying the reason when the window
     * refused it, which is what its status bar says.
     */
    async verb(name: string): Promise<boolean> {
        if (this.closed) return false;
        await (this.hostOf as GuiHost).verb(this.opened(), String(name));
        return true;
    }

    /** **A hand played to the window**, at `(x, y)` in its device pixels; whether it was sent, once taken. */
    async pointer(kind: "press" | "move" | "release", x: number, y: number, mods = ""): Promise<boolean> {
        if (this.closed) return false;
        (this.hostOf as GuiHost).pointer(this.opened(), kind, x, y, mods);
        await this.stepTaken();
        return true;
    }

    /** A press and a release at `(x, y)`, with `mods` held. */
    async click(x: number, y: number, mods = ""): Promise<boolean> {
        if (this.closed) return false;
        (this.hostOf as GuiHost).pointer(this.opened(), "press", x, y, mods);
        return this.pointer("release", x, y, mods);
    }

    /** **A drag from `start` to `end`**, as a hand makes it. */
    async drag(start: [number, number], end: [number, number], mods = "", steps = 8): Promise<boolean> {
        const [x0, y0] = start;
        const [x1, y1] = end;
        if (this.closed) return false;
        (this.hostOf as GuiHost).pointer(this.opened(), "press", x0, y0, mods);
        const n = Math.max(Math.trunc(steps), 1);
        for (let i = 1; i <= n; i++) {
            const t = i / n;
            (this.hostOf as GuiHost).pointer(this.opened(), "move", x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, mods);
        }
        return this.pointer("release", x1, y1, mods);
    }

    /** **A key pressed on the window**, with `mods` held; whether it was sent, once taken. */
    async pressKey(key: string, mods = ""): Promise<boolean> {
        if (this.closed) return false;
        (this.hostOf as GuiHost).pressKey(this.opened(), key, mods);
        await this.stepTaken();
        return true;
    }

    /** **Text typed into the window**, a key per character; whether it was sent, once taken. */
    async typeText(text: string): Promise<boolean> {
        if (this.closed) return false;
        (this.hostOf as GuiHost).typeText(this.opened(), text);
        await this.stepTaken();
        return true;
    }

    /** **Write the window's picture to `path`** as a PNG, and answer the path. */
    async capture(path: string, timeout = 5.0): Promise<string> {
        return (this.hostOf as GuiHost).capture(this.opened(), path, timeout);
    }

    /** **What the window costs, and why.** */
    async activity(timeout = 1.0): Promise<WindowActivity> {
        return (this.hostOf as GuiHost).activity(this.opened(), timeout);
    }

    /** **What the window costs over the next `seconds`.** */
    async profile(seconds = 5.0, timeout = 1.0): Promise<WindowProfile> {
        return (this.hostOf as GuiHost).profile(this.opened(), seconds, timeout);
    }

}

/** **The transport a roll or a page plays on**, as a script plays it, in beats: its window's own, each verb one call to the application. */
export class HostedTransport extends MultitrackTransport {
    private readonly hosted: HostedEditor & { showSpan(span: readonly [number, number] | null): Promise<void> };

    constructor(editor: HostedEditor & { showSpan(span: readonly [number, number] | null): Promise<void> }) {
        super(editor);
        this.hosted = editor;
    }

    /** The time range the space bar plays, `[start, end]` in beats, which a Shift+drag on a roll's ruler sweeps; `null` with none. */
    async span(): Promise<[number, number] | null> {
        const written = (await this.hosted.coreCall("range")).range;
        return Array.isArray(written) ? [Number(written[0]), Number(written[1])] : null;
    }

    /** Draws a time range, or none. */
    async setSpan(span: readonly [number, number] | null): Promise<void> {
        await this.hosted.showSpan(span);
    }

    /** The loop switch: over `start`..`end` beats when both are given, else over the span or every note. */
    async loop(start: number | null = null, end: number | null = null, { on = true }: { on?: boolean } = {}): Promise<this> {
        const args: Record<string, unknown> = { looping: Boolean(on) };
        if (start !== null && end !== null) args.range = [Number(start), Number(end)];
        await this.hosted.act("loop", args);
        return this;
    }
}
