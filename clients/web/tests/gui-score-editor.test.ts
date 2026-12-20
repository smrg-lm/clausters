// The score editor's handler: which call each member makes through the
// application door, how it reads the answer, and the page's score following the
// window's while it is open (mirrors clients/python/tests/test_gui_score_editor.py).
// What a gesture does on the page is the application's and tested in its crate.
//
// Needs `./build.sh` (the core wasm) and `third_party/build-verovio-wasm.sh`
// (the engraver in `vendor/`); skips itself, loudly, when the engraver is not
// built. Run with `npm test`.

import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import test from "node:test";

import { loadCore } from "../src/base/core.ts";
import { Score } from "../src/notation/index.ts";
import { setEngraverUrl } from "../src/page.ts";
import { HostedTransport, ScoreEditor, edit } from "../src/gui/editing/index.ts";
import type { GuiHost } from "../src/gui/host.ts";
import { Event } from "../src/seq/event.ts";
import { EventSequence } from "../src/seq/sequence.ts";
import { JsEventSequence } from "../src/core/clausters_core_web.js";

const engraver = new URL("../vendor/verovio/verovio.js", import.meta.url);
const PHRASE = "@clef:G-2\n@timesig:4/4\n@data:4CDEF/ 4GABc'/";

await loadCore();

type Call = Record<string, any>;

/** A host whose window holds a score of its own, which the door's `page` calls read. */
class FakeHost {
    /** A carrier over another machine's files: a path goes as typed. */
    readonly connection = {};
    calls: Call[] = [];
    verbs: string[] = [];
    window: Score | null = null;
    sequence: unknown = null;
    /** The sequence a page is over, as the window holds it, and what each change moves. */
    held: JsEventSequence | null = null;
    version = 1;
    closedHandlers = new Map<number, () => void>();
    open = new Set<number>();
    next = 20;
    answers: Record<string, unknown> = {};

    /** What listens to the window's messages. */
    listeners = new Set<(msg: { addr: string; args: unknown[] }) => void>();
    empty = false;

    async openApp(app: string, options: Call = {}): Promise<number> {
        this.calls.push({ open: app, options });
        this.empty = options.mei === undefined && options.sequence === undefined && options.over === undefined;
        if (!this.empty) this.window = await Score.open(options.mei as string);
        this.sequence = options.sequence ?? this.sequence;
        if (options.sequence !== undefined) this.held = new JsEventSequence(JSON.stringify(options.sequence));
        this.next += 1;
        this.open.add(this.next);
        return this.next;
    }

    async callApp(window: number | { id: number }, call: Call): Promise<unknown> {
        const id = typeof window === "number" ? window : window.id;
        this.calls.push({ window: id, ...call });
        if (call.query === "file") return { empty: this.empty };
        if (call.query !== undefined) return {};
        if (call.member !== undefined) {
            const verb = call.member.verb;
            if (verb === "value") return { value: [1, 8] };
            if (verb === "input") return { dotted: true };
            if (verb === "unsaved") return { unsaved: false };
            return {};
        }
        const doing = call.do as Call;
        if (doing.verb === "page") {
            if (doing.call.verb === "mei") return { mei: this.window!.mei() };
            if (doing.call.verb === "apply") return this.window!.apply(doing.call.op);
            return null;
        }
        if (doing.verb === "handle") {
            const from = this.version;
            if (doing.call.verb !== "state") this.version += 1;
            const answer = doing.call.verb === "record" ? true : JSON.parse(this.held!.call(JSON.stringify(doing.call)));
            return doing.versioned === true ? { answer, from, version: this.version } : answer;
        }
        if (doing.verb === "act") return { changed: doing.call.action !== "refused", refused: doing.call.action === "refused" ? "why" : null };
        if (doing.verb === "save") return { destination: doing.path ?? "/kept.mei" };
        if (doing.verb === "new_file" && this.empty) {
            this.empty = false;
            return null;
        }
        if (doing.verb === "open_file" && doing.path === "/bad.mei") throw new Error("/bad.mei: no such file");
        if (doing.verb === "new_file" || doing.verb === "open_file" || doing.verb === "close_file") {
            this.empty = doing.verb === "close_file";
            for (const listener of this.listeners) {
                listener({ addr: "/gui_app_released", args: [id, JSON.stringify({ mei: this.window!.mei(), path: "/let-go.mei" })] });
            }
            return null;
        }
        if (doing.verb === "close") {
            this.open.delete(id);
            this.closedHandlers.get(id)?.();
            return false;
        }
        if (doing.verb === "playing") return true;
        return null;
    }

    closedWith(): unknown {
        return { mei: this.window!.mei(), path: "/left.mei" };
    }

    setClosedHandler(id: number, handler: (() => void) | null): void {
        if (handler === null) this.closedHandlers.delete(id);
        else this.closedHandlers.set(id, handler);
    }

    isOpen(id: number): boolean {
        return this.open.has(id);
    }

    onMessage(listener: (msg: { addr: string; args: unknown[] }) => void): () => void {
        this.listeners.add(listener);
        return () => this.listeners.delete(listener);
    }

    /** The window's step taken: what a client asks after each one. */
    async query(id: number): Promise<{ id: number; type: string; props: Record<string, string> }> {
        return { id, type: "window", props: {} };
    }

    verb(_window: unknown, name: string): void {
        this.verbs.push(name);
    }

    async waitWhile(pred: () => boolean): Promise<boolean> {
        return !pred();
    }

    asHost(): GuiHost {
        return this as unknown as GuiHost;
    }
}

if (!existsSync(engraver)) {
    test("the engraver is built", { skip: "run third_party/build-verovio-wasm.sh" }, () => {});
} else {
    setEngraverUrl(engraver.href);

    test("a score opens in the application, and a verb is a call to it", async () => {
        const host = new FakeHost();
        const score = await Score.open(PHRASE);
        const editor = new ScoreEditor(score, { value: [1, 8], chrome: false, width: 900 });
        await editor.open(host.asHost());
        const opened = host.calls[0]!;
        assert.equal(opened.open, "score");
        assert.ok(String(opened.options.mei).includes("<mei"));
        assert.deepEqual(opened.options.value, [1, 8]);
        assert.equal(opened.options.chrome, false);
        assert.equal(opened.options.w, 900);
        assert.equal(score.window, editor);
        assert.ok(host.calls.some((c) => c.do?.verb === "end" && c.do.end === "contents"), "a pass ends where the music does");
        assert.equal(await editor.articulation("stacc"), true);
        assert.deepEqual(host.calls.find((c) => c.do?.verb === "act")!.do.call, { action: "articulation", name: "stacc" });
        assert.equal(editor.refused, undefined);
        await editor.select([1, "a-slur-1-3"]);
        assert.deepEqual(host.calls.find((c) => c.do?.call?.verb === "select")!.do.call.items, [1, "a-slur-1-3"]);
        assert.deepEqual(await editor.value(), [1, 8]);
        await editor.setValue([1, 2]);
        assert.ok(host.calls.some((c) => c.do?.verb === "set" && String(c.do.call.value) === "1,2"));
        assert.equal(await editor.dotted(), true);
        assert.equal(await editor.selectLeft(), true);
        assert.deepEqual(host.verbs, ["select_left"]);
        await editor.close();
    });

    test("a score's change goes to the window, and a close hands it back", async () => {
        const host = new FakeHost();
        const score = await Score.open(PHRASE);
        const editor = new ScoreEditor(score);
        await editor.open(host.asHost());
        const { id } = (score.sheet() as any).staves[0].voices[0].items[0];
        assert.equal(score.apply({ op: "set_marks", id, marks: { articulations: ["stacc"] } } as never), true);
        assert.ok((score.sheet() as any).staves[0].voices[0].items[0].marks, "the copy answers at once");
        await editor.call({ query: "history" });
        assert.ok(host.calls.some((c) => c.do?.verb === "page" && c.do.call.verb === "apply"));
        assert.ok(host.window!.mei().includes("stacc"), "and the window has it");
        await editor.close();
        assert.equal(score.window, null);
        assert.equal(score.path, "/left.mei");
        assert.ok(score.mei().includes("stacc"), "it holds what the window left");
    });

    test("the score's file is the application's", async () => {
        const host = new FakeHost();
        const score = await Score.open(PHRASE);
        const editor = new ScoreEditor(score);
        await editor.open(host.asHost());
        assert.equal(await editor.save("/a.mei"), "/a.mei");
        assert.equal(score.path, "/a.mei");
        assert.equal(await editor.unsaved(), false);
        await editor.close();
    });

    for (const [name, change] of [
        ["close file", (editor: ScoreEditor) => editor.closeFile()],
        ["new file", (editor: ScoreEditor) => editor.newFile()],
        ["open file", (editor: ScoreEditor) => editor.openFile("/b.mei")],
    ] as const) {
        test(`${name} lets the score go, and the window stays the handler's`, async () => {
            const host = new FakeHost();
            const score = await Score.open(PHRASE);
            const editor = new ScoreEditor(score);
            const window = await editor.open(host.asHost());
            let told = 0;
            editor.onClosed(() => (told += 1));
            await change(editor);
            assert.equal(editor.closed, false, "the handler still holds the window");
            assert.equal(told, 0, "the window did not close");
            assert.equal(score.window, null);
            assert.equal(score.path, "/let-go.mei", "the score holds what the window left");
            assert.equal(host.isOpen(window.id), true, "the window stays");
        });
    }

    test("a file that does not read leaves the handler on its window", async () => {
        const host = new FakeHost();
        const score = await Score.open(PHRASE);
        const editor = new ScoreEditor(score);
        await editor.open(host.asHost());
        await assert.rejects(editor.openFile("/bad.mei"));
        assert.equal(editor.closed, false);
        assert.equal(score.window, editor);
    });

    test("a window over no score has no document until one is made", async () => {
        const host = new FakeHost();
        const editor = new ScoreEditor();
        await editor.open(host.asHost());
        assert.equal(host.calls[0]!.options.mei, undefined);
        assert.equal(editor.score, null);
        assert.equal(await editor.hasDocument(), false);
        await editor.newFile();
        assert.equal(await editor.hasDocument(), true);
        assert.equal(await editor.save("/made.mei"), "/made.mei");
    });

    test("a page over a sequence takes its changes without reading it again, and the page again", async () => {
        const host = new FakeHost();
        const sequence = new EventSequence([[0, new Event({ midinote: 60, dur: 1 })], [1, new Event({ midinote: 62, dur: 1 })]]);
        const page = await ScoreEditor.over(sequence);
        await page.open(host.asHost());
        const reads = (verb: string, called: string) =>
            host.calls.filter((c) => c.do?.verb === verb && c.do.call?.verb === called).length;
        const opened = [reads("handle", "state"), reads("page", "mei")];
        const [first, second] = [...sequence.events] as [any, any];
        first.set("midinote", 64);
        second.at = 2;
        await page.query("history");
        assert.deepEqual([reads("handle", "state"), reads("page", "mei")], [opened[0], opened[1]! + 1]);
        assert.deepEqual(sequence.data(), JSON.parse(host.held!.call(JSON.stringify({ verb: "state" }))));
        assert.equal(await page.move(1), true);
        assert.equal(reads("handle", "state"), opened[0]! + 1, "an edit of the page changes the sequence");
        await page.close();
    });

    test("a page over a sequence opens beside a roll, and plays on a transport of its own", async () => {
        const host = new FakeHost();
        const take = new EventSequence([[0, new Event({ midinote: 60, dur: 1 })]]);
        const page = await edit(take, { host: host.asHost(), view: "score", division: 8 });
        assert.ok(page instanceof ScoreEditor);
        assert.equal(page.sequence, take);
        assert.equal(page.structure, take);
        assert.ok(host.calls[0]!.options.sequence, "the sequence is handed over");
        assert.equal(host.calls[0]!.options.how.division, 8);
        assert.equal(await edit(take, { host: host.asHost(), view: "score" }), page);
        await assert.rejects(edit(take, { view: "tablature", open: false } as never) as Promise<unknown>, /no view/);
        await page.play(1);
        assert.ok(host.calls.some((c) => c.do?.verb === "play" && c.do.beat === 1));
        assert.ok(page.transport instanceof HostedTransport);
        await page.close();
    });
}
