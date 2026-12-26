// `AudioEditor`: the handler of the audio editor the GUI host holds, with
// the same cases as the Python client's `tests/test_gui_audio.py`.
//
// What is checked is this client's half: which call each member makes
// through the application door (`GuiHost.openApp`, `GuiHost.callApp`), and
// how it reads the answer. What the application does with a call is the
// host's and is tested there (`crates/clausters-gui/src/host/audio_editor.rs`).

import assert from "node:assert/strict";
import test from "node:test";

import { AudioEditor, edit, openApp, readsInPlace } from "../src/gui/editing/index.ts";
import type { GuiHost } from "../src/gui/host.ts";
import { Segment } from "../src/segments.ts";
import { SoundFile } from "../src/soundfile.ts";

const SR = 48_000;

type Call = Record<string, any>;

/** A host that answers the door from a table, and records the calls. */
class FakeHost {
    /** A carrier over another machine's files: a path goes as typed. */
    readonly connection = {};
    calls: (["open", string, Record<string, unknown>] | ["call", number, Call])[] = [];
    verbs: [number, string][] = [];
    open = new Set<number>();
    answers: Record<string, unknown>;

    constructor(answers: Record<string, unknown> = {}) {
        this.answers = {
            binding: { rate: SR, cursor: 4_800, dirty: false, layers: ["waveform"] },
            history: { version: 3, canUndo: true, canRedo: false, undoLabel: "cut", redoLabel: null },
            transport: { transport: 2, span: [0.5, 1.0], looping: false },
            ...answers,
        };
    }

    async openApp(app: string, options: Record<string, unknown> = {}): Promise<number> {
        this.calls.push(["open", app, { ...options }]);
        this.open.add(7);
        return 7;
    }

    async callApp(window: number | { id: number }, call: Call): Promise<unknown> {
        const id = typeof window === "number" ? window : window.id;
        this.calls.push(["call", id, call]);
        const verb = call.member?.verb ?? call.query ?? call.do?.verb;
        const answer = this.answers[verb];
        if (answer instanceof Error) throw answer;
        return typeof answer === "function" ? answer(call) : answer;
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

    async waitWhile(pred: () => boolean): Promise<boolean> {
        return !pred();
    }

    setClosedHandler(): void {}

    onMessage(): () => void {
        return () => {};
    }

    closedWith(): unknown {
        return null;
    }

    closedSnapshot(): unknown {
        return null;
    }

    /** The last call's object. */
    last(): Call {
        const call = this.calls[this.calls.length - 1]!;
        return call[2] as Call;
    }
}

const aFile = (path = "/takes/take.wav", codec = "wav") => new SoundFile(path, 48_000, 1, SR, codec, "float");

async function opened(answers: Record<string, unknown> = {}): Promise<[AudioEditor, FakeHost]> {
    const host = new FakeHost(answers);
    const editor = await edit(aFile(), { host: host as unknown as GuiHost });
    return [editor, host];
}

test("edit opens the take alone beside the application", async () => {
    const host = new FakeHost();
    const view = await edit(aFile(), { host: host as unknown as GuiHost });
    assert.deepEqual(host.calls[0], ["open", "audio", { title: "Audio", path: "/takes/take.wav", chrome: false }]);
    assert.equal(await edit(aFile(), { host: host as unknown as GuiHost }), view);
    assert.notEqual(
        await openApp(aFile(), { host: host as unknown as GuiHost }), view,
        "the application is another window",
    );
});

test("a title and layers are the open's", async () => {
    const host = new FakeHost();
    await edit(aFile("/takes/other.wav"), {
        host: host as unknown as GuiHost, title: "other", layers: ["spectrogram"],
    });
    assert.equal((host.calls[0]![2] as Record<string, unknown>).title, "other");
    assert.deepEqual(host.last(), {
        do: { verb: "verb", call: { verb: "layers", version: 3, stack: ["spectrogram"] } },
    });
});

test("a buffer is not edited", async () => {
    const buffer = { bufnum: 3, setSamples() {} };
    await assert.rejects(edit(buffer, { host: new FakeHost() as unknown as GuiHost }), /sound files/);
});

test("silence not on disk opens as a new file and a compressed one opens", async () => {
    const host = new FakeHost();
    await openApp(SoundFile.empty(2, 100, SR), { host: host as unknown as GuiHost });
    assert.deepEqual(host.calls[0], ["open", "audio", { title: "Audio" }]);
    assert.deepEqual(host.calls[host.calls.length - 1]![2], {
        do: { verb: "newFile", shape: { channels: 2, frames: 100, rate: SR } },
    });
    assert.equal(readsInPlace(aFile("/takes/take.mp3", "mp3")), false);
    await edit(aFile("/takes/take.mp3", "mp3"), { host: new FakeHost() as unknown as GuiHost, open: false });
});

test("what the editor holds is read from the application", async () => {
    const [editor] = await opened({
        file: { path: "/takes/take.wav", frames: 24_000, channels: 1, rate: SR, codec: "wav", sample_format: "float" },
        segments: { parts: [{ path: "/takes/take.wav", start: 0, frames: 24_000 }] },
    });
    const file = (await editor.file())!;
    assert.deepEqual([file.path, file.frames, file.sampleRate], ["/takes/take.wav", 24_000, SR]);
    assert.deepEqual(await editor.parts(), [{ path: "/takes/take.wav", start: 0, frames: 24_000 }]);
    assert.ok(Math.abs((await editor.cursor())! - 0.1) < 1e-9);
    assert.equal(await editor.dirty(), false);
    assert.deepEqual(await editor.layers(), ["waveform"]);
    assert.deepEqual(
        [await editor.canUndo(), await editor.canRedo(), await editor.undoLabel()],
        [true, false, "cut"],
    );
});

test("a verb that needs a file says none is open", async () => {
    const [editor] = await opened({ file: { error: "no file is open" } });
    await assert.rejects(editor.file(), RangeError);
});

test("a save waits for the application and answers the path", async () => {
    const [editor, host] = await opened({
        save: (call: Call) => ({ destination: { path: call.do.request.path } }),
    });
    assert.equal(await editor.save({ path: "/takes/out.wav", sampleFormat: "int16" }), "/takes/out.wav");
    assert.deepEqual(host.last(), { do: { verb: "save", request: { format: "int16", path: "/takes/out.wav" } } });
});

test("what the application raises is raised", async () => {
    const [editor] = await opened({ save: new Error("the window closed") });
    await assert.rejects(editor.save(), /window closed/);
});

test("the transport is the application's", async () => {
    const [editor, host] = await opened({ playing: true });
    const t = editor.transport;
    await t.play(1.5);
    await t.locate(0.25);
    await t.loop(0.5, 1.0);
    assert.deepEqual(await t.span(), [0.5, 1.0]);
    assert.equal(await t.looping(), false);
    assert.equal(await t.playing(), true);
    const done = host.calls.filter((c) => c[0] === "call" && "do" in (c[2] as Call)).map((c) => (c[2] as Call).do);
    assert.deepEqual(done.slice(0, 5), [
        { verb: "play", at: 1.5 },
        { verb: "locate", at: 0.25 },
        { verb: "span", show: true, span: [0.5, 1.0] },
        { verb: "looping", on: true },
        { verb: "playing" },
    ]);
});

test("what is marked is the span over the file", async () => {
    const [editor, host] = await opened({
        file: { path: "/takes/take.wav", frames: 48_000, channels: 1, rate: SR, codec: "wav", sample_format: "float" },
    });
    const marked = (await editor.selected())!;
    assert.equal(marked.start, 24_000);
    assert.ok(Math.abs(marked.duration - 0.5) < 1e-12);
    assert.equal(marked.source!.path, "/takes/take.wav");
    await editor.select(new Segment(marked.source, 4_800, 0.2));
    assert.deepEqual(host.last(), { do: { verb: "span", show: true, span: [0.1, 0.30000000000000004] } });
    await editor.unselect();
    assert.deepEqual(host.last(), { do: { verb: "span", show: true, span: null } });
});

test("an undo is the window's event against the version now", async () => {
    const [editor, host] = await opened();
    assert.equal(await editor.undo(), true);
    assert.deepEqual(host.last(), { do: { verb: "event", addr: "/gui_event", args: [7, 0, 3, "undo"] } });
    // nothing to redo asks nothing of the take
    const before = host.calls.length;
    assert.equal(await editor.redo(), false);
    assert.ok(host.calls.slice(before).every((c) => !("do" in (c[2] as Call))));
});

test("a state of the history is the window's event too", async () => {
    const [editor, host] = await opened({
        history: {
            version: 5, canUndo: true, canRedo: true, undoLabel: "cut", redoLabel: "paste",
            entries: ["cut", "paste"], state: 1,
        },
    });
    assert.deepEqual([await editor.historyEntries(), await editor.historyState()], [["cut", "paste"], 1]);
    assert.equal(await editor.goToState(0), true);
    assert.deepEqual(host.last(), {
        do: { verb: "event", addr: "/gui_event", args: [7, 0, 5, "go_to_state:0"] },
    });
    // the state it is in, and one past the last, which is the last
    assert.equal(await editor.goToState(1), false);
    assert.equal(await editor.goToState(9), true);
});

test("the window's verbs go to its window", async () => {
    const [editor, host] = await opened();
    await editor.cut();
    await editor.reverse();
    assert.deepEqual(host.verbs, [[7, "cut"], [7, "reverse"]]);
});

test("a channel refused is raised", async () => {
    const [editor] = await opened({ verb: { reason: "the take has 1 channel" } });
    await assert.rejects(editor.foldChannel(3), /1 channel/);
});

test("the channels an edit acts on are the window's", async () => {
    const [editor, host] = await opened({ edited_channels: { channels: [0, 1] }, verb: {} });
    assert.deepEqual(await editor.editedChannels(), [0, 1]);
    await editor.editChannels([1]);
    assert.deepEqual((host.last() as { do: { call: { channels: number[] } } }).do.call.channels, [1]);
    await editor.editChannels();
    assert.deepEqual((host.last() as { do: { call: { channels: number[] } } }).do.call.channels, []);
});

test("how the take is listened to is the window's", async () => {
    const listening = { gain: 1, speed: 1.5 };
    const [editor, host] = await opened({ listening: { listening }, verb: {} });
    const said = () => (host.last() as { do: { call: Record<string, unknown> } }).do.call;
    assert.deepEqual(await editor.listening(), listening);
    await editor.setListening({ speed: 2, gain: 0.5 });
    assert.deepEqual([said().verb, said().speed, said().gain], ["set_listening", 2, 0.5]);
    await editor.nextView();
    assert.equal(said().verb, "next_view");
});

test("a region is selected and edited", async () => {
    const region = { start: 1, end: 2, low: 300, high: 600, mask: null };
    const [editor, host] = await opened({
        region: { region }, spectral: { spectral: { tool: "box" } }, verb: {}, act: { changed: true },
    });
    const said = () => (host.last() as { do: { call: Record<string, unknown> } }).do.call;
    await editor.setSpectral({ tool: "box", db: 6 });
    assert.equal(said().tool, "box");
    assert.deepEqual(await editor.spectral(), { tool: "box" });
    await editor.selectRegion(1, 2, { low: 300, high: 600, mask: [[true, false]] });
    assert.deepEqual([said().low, said().high, said().mask], [300, 600, [[true, false]]]);
    assert.deepEqual(await editor.region(), region);
    assert.equal(await editor.spectralAttenuate({ db: 20 }), true);
    assert.deepEqual([said().verb, said().db], ["spectral_attenuate", 20]);
});

test("a region is heard alone and measured", async () => {
    const statistics = { channels: [{ channel: 0, peak: 0.25, rms: 0.1, energy: 0.01 }] };
    const [editor, host] = await opened({
        hearing_region: { on: true }, verb: {}, measureRegion: { destination: { statistics } },
    });
    const said = () => (host.last() as { do: { call: Record<string, unknown> } }).do.call;
    await editor.hearRegion(true);
    assert.deepEqual([said().verb, said().on], ["hear_region", true]);
    assert.equal(await editor.hearingRegion(), true);
    assert.deepEqual(await editor.measureRegion(), statistics);
    assert.deepEqual(host.last(), { do: { verb: "measureRegion" } });
});

test("the envelope is one action", async () => {
    const [editor, host] = await opened({ act: { changed: true } });
    assert.equal(await editor.setEnvelope([0, 1, 1, 0]), true);
    assert.deepEqual(host.last(), { do: { verb: "act", call: { verb: "setautomation", points: [0, 1, 1, 0] } } });
});

test("the markers are one action", async () => {
    const [editor, host] = await opened({ act: { changed: true } });
    assert.equal(await editor.setMarkers([[0.5, "verse", "#ff0000"], [0.1, null]]), true);
    assert.deepEqual(host.last(), {
        do: { verb: "act", call: { verb: "setmarkers", markers: [[0.5, "verse", "#ff0000"], [0.1, null, null]] } },
    });
});

test("what a hand does to the take is one action each", async () => {
    const [editor, host] = await opened({ act: { changed: true } });
    assert.equal(await editor.draw([[10, 0.5], [14.2, -0.5]]), true);
    assert.deepEqual(host.last().do.call, { verb: "draw", channel: 0, points: [[10, 0.5], [14, -0.5]] });
    assert.equal(await editor.moveSample(40, 0.25, 1), true);
    assert.deepEqual(host.last().do.call, { verb: "sample", channel: 1, frame: 40, value: 0.25 });
    const other = new SoundFile("/takes/other.wav", 96_000, 2, SR, "wav", "float");
    assert.equal(await editor.insert(new Segment(other, 4_800, 0.5), 100), true);
    assert.deepEqual(host.last().do.call, {
        verb: "insert",
        part: { path: "/takes/other.wav", start: 4_800, frames: 24_000, source_channels: 2, source_frames: 96_000, source_rate: SR },
        at: 100,
    });
    await assert.rejects(editor.insert(new Segment(SoundFile.empty(1, 100, SR), 0, 0.001), 0), /write the samples/);
});

test("a stroke refused is raised", async () => {
    const [editor] = await opened({ act: { reason: "the stroke is outside the take" } });
    await assert.rejects(editor.draw([[0, 0.5]], 3), /outside/);
});

test("closing asks the application and the window goes when it says", async () => {
    const [editor, host] = await opened();
    await editor.close();
    assert.deepEqual(host.last(), { do: { verb: "close" } });
    assert.equal(editor.closed, false, "the window goes when the host says so");
    host.open.delete(7);
    assert.equal(editor.closed, true);
    const before = host.calls.length;
    await editor.close();
    assert.equal(host.calls.length, before, "a closed editor asks nothing");
});

test("an editor not opened says so", async () => {
    const editor = new AudioEditor(aFile());
    assert.equal(editor.closed, true);
    assert.equal(editor.window, null);
    await assert.rejects(editor.file(), /open/);
});
