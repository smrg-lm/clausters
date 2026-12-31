// `MultitrackEditor`: the handler of the multitrack the GUI host holds, over
// a saved file or over a multitrack handed to it whole, with the same
// cases as the Python client's `tests/test_gui_multitrack_edit.py`.
//
// What is checked is this client's half: which call each member makes
// through the application door (`GuiHost.openApp`, `GuiHost.callApp`), how
// it reads the answer, and the page's multitrack forwarding its changes to
// the window's while it is open. What the application does with a call is
// the host's and is tested there (`crates/clausters-gui/src/host/audio_editor.rs`).

import assert from "node:assert/strict";
import test from "node:test";

import { MultitrackEditor, edit, openApp } from "../src/gui/editing/index.ts";
import type { GuiHost } from "../src/gui/host.ts";
import { Content, Multitrack, Region, Source, Track } from "../src/document.ts";
import { MultitrackFile } from "../src/gui/editing/multitrack-file.ts";
import { Event } from "../src/seq/event.ts";
import { EventSequence } from "../src/seq/sequence.ts";
import { loadCore } from "../src/base/core.ts";

await loadCore();

type Call = Record<string, any>;

/**
 * A host that answers the door from a table, and records the calls. Its
 * window holds a multitrack of its own, which a `handle` call reads and edits
 * as the application's does.
 */
class FakeHost {
    /** A carrier over another machine's files: a path goes as typed. */
    readonly connection = {};
    calls: (["open", string, Record<string, unknown>] | ["call", number, Call])[] = [];
    verbs: [number, string][] = [];
    open = new Set<number>();
    held: Multitrack | null = null;
    path: string | null = null;
    snapshot: unknown = null;
    recorded: [string | undefined, unknown[]][] = [];
    closedHandler: (() => void) | null = null;
    left: unknown = null;
    answers: Record<string, unknown> = {
        playing: true,
        save: { destination: "/songs/song.clmt" },
        output: { tracks: { "1": [0.5] }, starved: 0 },
        history: { canUndo: true, canRedo: false, undoLabel: "rename", redoLabel: null },
    };

    constructor(answers: Record<string, unknown> = {}) {
        Object.assign(this.answers, answers);
    }

    async openApp(app: string, options: Record<string, unknown> = {}): Promise<number> {
        this.calls.push(["open", app, { ...options }]);
        const snapshot = options.snapshot as Call | undefined;
        this.bind(snapshot !== undefined ? snapshot.file.multitrack ?? {} :
            "path" in options || "multitrack" in options ? options.multitrack ?? {} : null,
            snapshot?.path ?? options.path ?? null);
        this.open.add(9);
        return 9;
    }

    async releaseApp(window: number): Promise<{ left: unknown; snapshot: unknown }> {
        this.calls.push(["call", window, { release: true }]);
        this.left = this.held?.write() ?? null;
        this.open.delete(window);
        return { left: this.left, snapshot: null };
    }

    async appWindows(): Promise<{ window: number; app: string; title: string; held: boolean; path: string | null }[]> {
        return [{ window: 9, app: "multitrack", title: "raw", held: false, path: "/songs/raw.clmt" }];
    }

    async callApp(window: number | { id: number }, call: Call): Promise<unknown> {
        const id = typeof window === "number" ? window : window.id;
        this.calls.push(["call", id, call]);
        if (call.query !== undefined) return this.answers[call.query];
        if (call.read !== undefined) return { version: 7, multitrack: this.held?.write() ?? null };
        // **a box's roll**: the window the host opened for it, or its refusal
        if (call.roll !== undefined) {
            if (call.roll !== this.rollBox) throw new RangeError("the box holds no notes");
            return { window: 12 };
        }
        const doing = call.do as Call;
        if (id === 12) return doing.verb === "handle" ? this.rollState : null;
        if (doing.verb === "handle") {
            const { verb, ...args } = doing.call as Call;
            if (verb === "record") {
                this.recorded.push([doing.label, args.legs as unknown[]]);
                return true;
            }
            const answer = this.held!.call(verb, args);
            if (verb === "apply" && doing.record !== false) this.recorded.push([doing.label, [args.intent]]);
            return answer;
        }
        if (doing.verb === "close") {
            this.closeWindow();
            return false;
        }
        if (doing.verb === "new_file" || doing.verb === "close_file" || (doing.verb === "open" && doing.file !== undefined)) {
            // the window lets go of its file, as the host says it
            const path = (doing.file as string | undefined) ?? null;
            this.release(doing.verb === "close_file" ? null : (new Multitrack().write() as Call), path);
            return null;
        }
        return this.answers[doing.verb];
    }

    /** The file the window shows, as the application holds it. */
    bind(written: Call | null, path: unknown = null): void {
        this.path = path === null ? null : String(path);
        this.held = written === null ? null : Multitrack.read(written);
    }

    /** What the window hands back of its file: a `/gui_app_open` snapshot. */
    snapshotOf(): unknown {
        if (this.held === null) return null;
        return { file: { format: new MultitrackFile().format, multitrack: this.held.write(), sources: {} }, path: this.path, saved: null };
    }

    /** The window goes, as the host says it: what it left the multitrack as rides with the close. */
    closeWindow(): void {
        this.left = this.held?.write() ?? null;
        this.snapshot = this.snapshotOf();
        this.open.delete(9);
        this.closedHandler?.();
    }

    /** The hand put another file in the window (`/gui_app_released`): its opener is handed the first, and the window goes on. */
    release(written: Call | null = null, path: string | null = null): void {
        const snapshot = this.snapshotOf();
        this.bind(written, path);
        for (const listen of [...this.listeners]) listen({ addr: "/gui_app_released", args: [9, JSON.stringify(snapshot)] });
    }

    closedSnapshot(): unknown {
        const snapshot = this.snapshot;
        this.snapshot = null;
        return snapshot;
    }

    closedWith(): unknown {
        const left = this.left;
        this.left = null;
        return left;
    }

    /** The window's step taken: what a client asks after each one. */
    async query(id: number): Promise<{ id: number; type: string; props: Record<string, string> }> {
        return { id, type: "window", props: {} };
    }

    verb(window: number | { id: number }, verb: string): void {
        this.verbs.push([typeof window === "number" ? window : window.id, verb]);
    }

    isOpen(id: number): boolean {
        return this.open.has(id);
    }

    /** What a box's roll holds, as its window answers it. */
    rollState: unknown = null;
    /** The box that holds notes. */
    rollBox: unknown = null;

    holdOpen(window: number): void {
        this.open.add(window);
    }

    async waitWhile(pred: () => boolean): Promise<boolean> {
        return !pred();
    }

    /** The page's subscribers, which the host's own messages reach. */
    listeners = new Set<(msg: { addr: string; args: unknown[] }) => void>();

    onMessage(handler: (msg: { addr: string; args: unknown[] }) => void): () => void {
        this.listeners.add(handler);
        return () => this.listeners.delete(handler);
    }

    /** What the host tells the page a hand did in its window. */
    handChanged(): void {
        for (const listen of [...this.listeners]) listen({ addr: "/gui_app_changed", args: [9, 2n] });
    }

    setClosedHandler(_id: number, handler: (() => void) | null): void {
        this.closedHandler = handler;
    }

    last(): Call {
        return this.calls[this.calls.length - 1]![2] as Call;
    }
}

function aFile(path = "/songs/song.clmt"): MultitrackFile {
    const file = new MultitrackFile();
    file.path = path;
    return file;
}

test("openApp opens a saved file in the multitrack application", async () => {
    const host = new FakeHost();
    const editor = await openApp(aFile(), { host: host as unknown as GuiHost });
    assert.ok(editor instanceof MultitrackEditor);
    assert.deepEqual(host.calls[0], ["open", "multitrack", { title: "song.clmt", path: "/songs/song.clmt", keeps: true }]);
    assert.ok(editor.window !== null && !editor.closed);
    assert.equal(await openApp(aFile(), { host: host as unknown as GuiHost }), editor, "a second call finds it");
    const view = await edit(aFile(), { host: host as unknown as GuiHost });
    assert.deepEqual(host.calls.filter((c) => c[0] === "open").at(-1), [
        "open", "multitrack", { title: "song.clmt", path: "/songs/song.clmt", chrome: false, keeps: true },
    ]);
    assert.equal(view.chrome, false);
});

test("a file with no file is refused", () => {
    assert.throws(() => new MultitrackEditor(new MultitrackFile()), /save it first/);
});

test("a multitrack opens as an untitled file", async () => {
    const host = new FakeHost();
    const multitrack = new Multitrack();
    multitrack.tracks.add("drums");
    const editor = await edit(multitrack, { host: host as unknown as GuiHost });
    assert.ok(editor instanceof MultitrackEditor);
    const [, app, options] = host.calls[0] as ["open", string, Record<string, any>];
    assert.equal(app, "multitrack");
    assert.equal(options.title, "Untitled");
    assert.equal(options.multitrack.tracks[0].name, "drums");
    assert.equal(editor.path, null);
    assert.equal(editor.file, null);
    assert.equal(await edit(multitrack, { host: host as unknown as GuiHost }), editor, "a second edit finds it");
});

test("the page's multitrack is the window's while it is open", async () => {
    const host = new FakeHost();
    const multitrack = new Multitrack();
    const track = multitrack.tracks.add("a");
    const editor = await edit(multitrack, { host: host as unknown as GuiHost });
    // a change is an edit of the window's, recorded under its label
    track.name = "b";
    assert.equal(track.name, "b", "the page's copy holds it at once");
    await editor.output();
    assert.equal((host.held!.call("track", { id: track.ident }) as Call).name, "b");
    assert.notEqual(host.recorded[host.recorded.length - 1]![0], undefined);
    // a block is one entry, recorded when it ends
    multitrack.history.entry("tidy", () => {
        track.muted = true;
        track.name = "c";
    });
    await editor.output();
    const [label, legs] = host.recorded[host.recorded.length - 1]!;
    assert.equal(label, "tidy");
    assert.equal(legs.length, 2);
    const history = multitrack.history as { undoLabel(): Promise<string | null>; canUndo(): Promise<boolean> };
    assert.equal(await history.undoLabel(), "rename");
    assert.equal(await history.canUndo(), true);
    // the window goes, and the multitrack holds what it left it as
    const tracks = (host.held!.write().tracks as Call[]).map((t) => ({ ...t, name: "last" }));
    host.held!.call("apply", { intent: { intent: "settracks", tracks } });
    host.closeWindow();
    assert.ok(editor.closed);
    assert.equal(track.name, "last");
    track.name = "mine again";
    assert.equal(track.name, "mine again", "and it is the page's again");
});

test("what a hand does in the window reaches the page's multitrack", async () => {
    const host = new FakeHost();
    const multitrack = new Multitrack();
    const track = multitrack.tracks.add("a");
    await edit(multitrack, { host: host as unknown as GuiHost });
    // a hand renames the track in the window
    const tracks = (host.held!.write().tracks as Call[]).map((t) => ({ ...t, name: "by hand" }));
    host.held!.call("apply", { intent: { intent: "settracks", tracks } });
    assert.equal(track.name, "a", "the page's copy until it is told");
    host.handChanged();
    const editor = (await edit(multitrack, { host: host as unknown as GuiHost })) as MultitrackEditor;
    await editor.output();
    assert.equal(track.name, "by hand", "told, the copy follows the window");
    host.closeWindow();
    assert.equal(host.listeners.size, 0, "a closed window is not listened to");
});

test("the page's copy is read again only where the window went elsewhere", async () => {
    const host = new FakeHost();
    const multitrack = new Multitrack();
    const track = multitrack.tracks.add("one");
    const editor = new MultitrackEditor(multitrack);
    await editor.open(host as unknown as GuiHost);
    const settled = async () => { await editor.output(); await new Promise((done) => setTimeout(done, 5)); };
    const reads = () => host.calls.filter(([kind, , call]) =>
        kind === "call" && (call as Call).do?.call?.verb === "state").length;
    await settled();
    const opened = reads();
    track.level = 0.5;
    track.level = 0.4;
    await settled();
    assert.equal(reads(), opened, "both took the same edits");
    assert.deepEqual(multitrack.write(), host.held!.write());
    // a hand's edit the page has not heard of yet
    host.held!.tracks.add("by hand");
    track.level = 0.3;
    await settled();
    assert.equal(reads(), opened + 1, "the window is at another version");
    assert.deepEqual(multitrack.write(), host.held!.write());
    track.level = 0.2;
    await settled();
    assert.equal(reads(), opened + 1, "and alike again");
    await editor.close();
});

test("the transport and the save are calls to the application", async () => {
    const host = new FakeHost();
    const editor = new MultitrackEditor(aFile("/songs/other.clmt"), { title: "mix" });
    await editor.open(host as unknown as GuiHost);
    await editor.transport.play(1.0, 2.0, { looping: true });
    assert.deepEqual(host.last(), { do: { verb: "play", looping: true, range: [1.0, 2.0] } });
    await editor.transport.stop(0.5);
    assert.deepEqual(host.last(), { do: { verb: "stop", mark: 0.5 } });
    await editor.transport.locate(3.0);
    assert.deepEqual(host.last(), { do: { verb: "locate", at: 3.0 } });
    assert.equal(await editor.transport.playing(), true);
    assert.equal((await editor.output()).starved, 0);
    assert.equal(await editor.save("/songs/song.clmt"), "/songs/song.clmt");
    assert.deepEqual(host.last(), { do: { verb: "save", path: "/songs/song.clmt" } });
    // an undo is a step of the window's history, carried to its end
    host.answers.undo = true;
    assert.equal(await editor.undo(), true);
    assert.ok(host.calls.some((c) => c[0] === "call" && JSON.stringify(c[2]) === JSON.stringify({ do: { verb: "undo" } })));
    assert.ok(await editor.split());
    assert.deepEqual(host.verbs[host.verbs.length - 1], [9, "split"]);
});

test("the grid is the window's", async () => {
    const host = new FakeHost({ verb: { grid: 0.5, snap: true } });
    const editor = await edit(aFile(), { host: host as unknown as GuiHost });
    assert.equal(await editor.grid(), 0.5);
    assert.equal(await editor.snapToGrid(), true);
    await editor.setGrid(0.25);
    assert.deepEqual(host.last(), { do: { verb: "verb", call: { verb: "sync", grid: 0.25 } } });
    await editor.setSnapToGrid(false);
    assert.deepEqual(host.last(), { do: { verb: "verb", call: { verb: "sync", snap: false } } });
});

test("what the headers show is the window's", async () => {
    const host = new FakeHost({ verb: { headers: ["gain", "mute", "pan"] } });
    const editor = await edit(aFile(), { host: host as unknown as GuiHost });
    assert.deepEqual(await editor.headerControls(), ["gain", "mute", "pan"]);
    await editor.setHeaderControls(["mute", "gain", "solo"]);
    assert.deepEqual(host.verbs.slice(-2), [[9, "header_pan"], [9, "header_solo"]]);
});

test("a verb over regions is the window's event with its numbers", async () => {
    // Each verb over regions is the window's event, its tag the verb's and
    // its numbers in one object; what is not said is left for the window to
    // read.
    const host = new FakeHost({ event: true, verb: { nudge: 0.125 } });
    const editor = await edit(new Multitrack(), { host: host as unknown as GuiHost });
    assert.equal(await editor.nudgeValue(), 0.125);
    await editor.setNudgeValue(0.5);
    assert.deepEqual(host.last(), { do: { verb: "verb", call: { verb: "sync", nudge: 0.5 } } });
    const sent = () => {
        const call = host.calls
            .map((c) => c[2] as { do?: { verb?: string; addr?: string; args?: unknown[] } })
            .filter((c) => c.do?.verb === "event")
            .at(-1) as { do: { addr: string; args: unknown[] } };
        assert.equal(call.do.addr, "/gui_event");
        return [call.do.args[3], call.do.args[4]];
    };
    assert.ok(await editor.nudge(undefined, { earlier: true }));
    assert.deepEqual(sent(), ["nudge_earlier", {}]);
    await editor.nudge(0.25);
    assert.deepEqual(sent(), ["nudge", { at: 0.25 }]);
    await editor.repeat(3, { linked: true });
    assert.deepEqual(sent(), ["repeat", { times: 3, linked: true }]);
    await editor.fadeShape("in", "curve", 2);
    assert.deepEqual(sent(), ["fade_shape", { edge: "in", shape: "curve", curve: 2 }]);
    await editor.stripSilence(-40);
    assert.deepEqual(sent(), ["strip_silence", { threshold: -40, shortest: 0.1, pad: 0.01 }]);
    await editor.channels("swap");
    assert.deepEqual(sent(), ["channels_swap", {}]);
    await editor.polarity();
    assert.deepEqual(sent(), ["polarity", {}]);
    // what a verb of the timeline is given by name is what it acts on
    const named = { ident: 7, id: 7 } as any;
    await editor.nextAlternate(named);
    assert.deepEqual(sent(), ["next_alternate", { regions: [7] }]);
    await editor.nextAlternate();
    assert.deepEqual(sent(), ["next_alternate", {}]);
    await editor.linkCurveRegions([named, named]);
    assert.deepEqual(sent(), ["link_curve_regions", { regions: [7, 7] }]);
    await editor.setTempo(2, 8, { ramp: true });
    assert.deepEqual(sent(), ["set_tempo", { tempo: 2, beat: 8, ramp: true }]);
    await editor.setMeter(3, 4, undefined, { to: 12 });
    assert.deepEqual(sent(), ["set_meter", { beats: 3, unit: 4, to: 12 }]);
    await editor.removeTempo(8);
    assert.deepEqual(sent(), ["remove_tempo", { beat: 8 }]);
    await editor.removeMeter();
    assert.deepEqual(sent(), ["remove_meter", {}]);
    await editor.align("end", 2);
    assert.deepEqual(sent(), ["align", { at: 2, edge: "end" }]);
    await editor.align("snap");
    assert.deepEqual(sent(), ["align_snap", { edge: "snap" }]);
    await editor.replaceSource(4, { everywhere: true });
    assert.deepEqual(sent(), ["replace_source_all", { source: 4 }]);
    await editor.timebase("stretched");
    assert.deepEqual(sent(), ["timebase_stretched", {}]);
    await editor.lock("position");
    assert.deepEqual(sent(), ["lock_position", {}]);
    // the tracks held, moved and out of sight, by their ids
    const [drums, bass] = [{ ident: 3 } as Track, { ident: 5 } as Track];
    await editor.holdTracks([drums, bass]);
    assert.deepEqual(sent(), ["hold_tracks", { tracks: [3, 5] }]);
    await editor.moveTracks([bass], drums);
    assert.deepEqual(sent(), ["move_tracks", { tracks: [5], before: 3 }]);
    await editor.hideTracks([drums], false);
    assert.deepEqual(sent(), ["hide_tracks", { tracks: [3], hidden: false }]);
    await editor.hideTracks();
    assert.deepEqual(sent(), ["hide_tracks", {}]);
    await editor.showEveryTrack();
    assert.deepEqual(sent(), ["show_every_track", {}]);
    await editor.commentTrack(drums, "mic 2");
    assert.deepEqual(sent(), ["comment_track", { track: 3, comment: "mic 2" }]);
    await editor.folderView(drums, "minimap");
    assert.deepEqual(sent(), ["folder_view", { track: 3, view: "minimap" }]);
    // a chain is held by the track itself, and not by any object with an ident
    const chain = editor.multitrack!.viewOf(Track, 3);
    await editor.stripSection(chain, "effects");
    assert.deepEqual(sent(), ["strip_section", { owner: { track: 3 }, section: "effects" }]);
    await editor.stripSection("master");
    assert.deepEqual(sent(), ["strip_section", { owner: "master" }]);
    // a chain is named by its owner, and a box's processes as the hand
    // chooses them in the effects' panel
    await editor.showEffects("master");
    assert.deepEqual(sent(), ["show_effects", { owner: "master" }]);
    const box = editor.multitrack!.viewOf(Region, 7);
    await editor.showEffects(box, { processes: true });
    assert.deepEqual(sent(), ["show_effects", { owner: { processes: 7 } }]);
    assert.throws(() => editor.showEffects("master", { processes: true }), TypeError);
    await editor.setSidechain(1, { track: drums, owner: "master" });
    assert.deepEqual(sent(), ["set_sidechain", { effect: 1, track: 3, owner: "master" }]);
    await editor.setSidechain(1, { bus: 9, owner: "master" });
    assert.deepEqual(sent(), ["set_sidechain", { effect: 1, bus: 9, owner: "master" }]);
    await editor.setSidechain(1, { owner: "master" });
    assert.deepEqual(sent(), ["set_sidechain", { effect: 1, owner: "master" }]);
    await editor.savePreset(1, "Big", { owner: chain });
    assert.deepEqual(sent(), ["save_preset", { effect: 1, preset: "Big", owner: { track: 3 } }]);
    await editor.loadPreset(1, "Big", { owner: chain });
    assert.deepEqual(sent(), ["load_preset", { effect: 1, preset: "Big", owner: { track: 3 } }]);
});

test("what the hand holds is the window's", async () => {
    const host = new FakeHost({ selected: { selected: [] } });
    const multitrack = new Multitrack();
    const editor = await edit(multitrack, { host: host as unknown as GuiHost });
    assert.deepEqual(await editor.selected(), []);
    host.answers.selected = { selected: [7] };
    const [region] = await editor.selected();
    assert.ok(region instanceof Region && region.ident === 7);
    assert.deepEqual(await editor.selected(), [region]);
    assert.deepEqual(host.last(), { query: "selected" });
    await editor.select([region!]);
    assert.deepEqual(host.last(), { do: { verb: "select", regions: [7] } });
    await editor.unselect();
    assert.deepEqual(host.last(), { do: { verb: "select", regions: [] } });
    host.closeWindow();
    assert.deepEqual(await editor.selected(), [], "nothing is marked with no window open");
});


test("a window that lets go of the file hands the multitrack back", async () => {
    const host = new FakeHost();
    const original = new Multitrack();
    const track = original.tracks.add("original");
    const editor = await edit(original, { host: host as unknown as GuiHost });
    track.name = "edited in the window";
    await editor.output();
    const replacement = new Multitrack();
    replacement.tracks.add("replacement");
    host.release(replacement.write(), "/songs/next.clmt");
    assert.ok(!editor.closed, "the handler still holds the window");
    assert.equal(editor.multitrack, original);
    assert.equal(track.name, "edited in the window", "what the window left it as");
    const asked = host.calls.length;
    track.name = "local again";
    await Promise.resolve();
    assert.equal(host.calls.length, asked, "the multitrack is the page's again");
    assert.equal([...host.held!.tracks][0]!.name, "replacement");
});

test("an editor can open without a file", async () => {
    const host = new FakeHost();
    const editor = new MultitrackEditor();
    await editor.open(host as unknown as GuiHost);
    assert.deepEqual(host.calls[0], ["open", "multitrack", { title: "Multitrack", keeps: true }]);
    assert.equal(editor.multitrack, null);
    assert.equal(editor.path, null);
    host.closeWindow();
    assert.ok(editor.closed);
    assert.equal(editor.multitrack, null);
});

test("reopening keeps the same object and its local changes", async () => {
    const host = new FakeHost();
    const original = new Multitrack();
    const track = original.tracks.add("original");
    const editor = await edit(original, { host: host as unknown as GuiHost });
    host.closeWindow();
    track.name = "after close";
    await editor.open(host as unknown as GuiHost);
    assert.equal(editor.multitrack, original);
    assert.equal(track.name, "after close");
    assert.ok(host.calls.filter(call => call[0] === "open").at(-1)![2].snapshot);
    host.closeWindow();
    assert.equal(track.name, "after close");
});

test("the window's file verbs hand the file back", async () => {
    const host = new FakeHost();
    const original = new Multitrack();
    original.tracks.add("original");
    const editor = (await edit(original, { host: host as unknown as GuiHost })) as MultitrackEditor;
    await editor.newFile();
    assert.deepEqual(host.last(), { do: { verb: "new_file" } });
    assert.ok(!editor.closed);
    assert.equal(editor.multitrack, original);
    await editor.openFile("/songs/next.clmt");
    assert.deepEqual(host.last(), { do: { verb: "open", path: "/songs/next.clmt" } });
    assert.ok(!editor.closed, "the window is still the handler's");
    await editor.closeFile();
    assert.deepEqual(host.last(), { do: { verb: "close_file" } });
    assert.ok(!editor.closed);
    assert.equal(host.held, null);
});


test("a box of notes opens its roll for the page", async () => {
    const host = new FakeHost();
    const onto = (source: number) =>
        Content.onto({ source: { source, lifetime: "session", generation: 0 }, start: 0, duration: 2 });
    const notes = new EventSequence([
        [0, new Event({ midinote: 60, sustain: 0.4 })],
        [0.5, new Event({ midinote: 64, sustain: 0.4 })],
    ]);
    host.rollState = notes.data();
    const file = aFile();
    const keys = file.multitrack.tracks.add("keys");
    const box = keys.activeTakeLane!.regions.add(0, 2, onto(7), { name: "keys" });
    const other = keys.activeTakeLane!.regions.add(4, 2, onto(3), { name: "take" });
    host.rollBox = box.ident;
    file.sources.set(7, Source.events(notes));
    const written = file.multitrack.write() as Call;
    const editor = (await edit(file, { host: host as unknown as GuiHost })) as MultitrackEditor;
    // the window holds the file's multitrack, as the application reads it
    // from its file, and the page's copy follows it
    host.bind(written, file.path);
    host.handChanged();
    await editor.output();
    await assert.rejects(editor.openRoll(other), RangeError, "a box of no notes opens nothing");
    const roll = await editor.openRoll(box);
    assert.ok(
        host.calls.some(([kind, window, call]) => kind === "call" && window === 9 && (call as Call).roll === box.ident),
        "the multitrack is asked for the box's roll",
    );
    assert.equal(roll.structure, notes);
    assert.equal(roll.id, 12);
    assert.ok(!roll.closed, "the page holds the window open until its close");
    assert.equal(await editor.openRoll(box), roll, "the window open is answered");
});

test("a window open already is listed and taken by its id", async () => {
    const host = new FakeHost();
    const { appWindows } = await import("../src/gui/editing/index.ts");
    const [listed] = await appWindows(host as unknown as GuiHost);
    assert.deepEqual(listed, {
        window: 9, app: "multitrack", title: "raw", held: false, path: "/songs/raw.clmt",
    });
    const editor = await openApp(null, { window: listed!, host: host as unknown as GuiHost });
    assert.ok(editor instanceof MultitrackEditor);
    assert.deepEqual(host.calls[0], ["open", "multitrack", { window: 9 }]);
    assert.equal(editor.multitrack, null, "nothing of the page's is the window's");
    assert.deepEqual(await editor.read(), [null, 7]);
    await assert.rejects(openApp(null, { window: 9, app: "multitrack", host: host as unknown as GuiHost }));
});

test("a window let go of hands the multitrack back and stays open", async () => {
    const host = new FakeHost();
    const original = new Multitrack();
    const track = original.tracks.add("first");
    const editor = await edit(original, { host: host as unknown as GuiHost });
    track.name = "named in the window";
    await editor.output();
    await editor.release();
    assert.ok(editor.closed, "the handle let go of it");
    assert.equal(track.name, "named in the window", "the page's holds what the window left");
    const asked = host.calls.length;
    track.name = "local again";
    await Promise.resolve();
    assert.equal(host.calls.length, asked, "the multitrack is the page's again");
});
