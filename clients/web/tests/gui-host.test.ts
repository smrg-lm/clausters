// `GuiHost` against a **native** GUI host: a real `clausters-gui --ws`
// (headless), one node process, the whole client surface over `OscWsInterface` --
// the browser's path into a desktop host, the same seam the audio-server test
// drives (`server.test.ts`). The in-page half of the acceptance, where the
// gestures and the bound path live, is `tests/gui.html`.
//
// Needs the host binary built (`cargo build` in crates/clausters-gui -- its own
// workspace); skips (does not fail) when it is missing, so `npm test` stays
// runnable from a source tree without that build.

import assert from "node:assert/strict";
import { access } from "node:fs/promises";
import test from "node:test";
import { setTimeout as sleep } from "node:timers/promises";
import { spawnChild } from "./child.ts";

import { OscWsInterface } from "../src/base/connection.ts";
import type { Connection } from "../src/base/connection.ts";
import { loadCore } from "../src/base/core.ts";
import { decodePacket, encodeMessage, oscArg } from "../src/base/osc.ts";
import type { MsgArg } from "../src/base/osc.ts";
import { formatWindowProfile, GuiHost, RENEW_EVERY } from "../src/gui/host.ts";
import {
    button, knob, label, pager, panel, slider, stack, tabs, toJson, waveform, window,
} from "../src/gui/guidef.ts";
import { control } from "../src/defs/index.ts";
import { param } from "../src/gui/param.ts";
import { Theme } from "../src/gui/theme.ts";
import type { GuiNode } from "../src/gui/guidef.ts";
import { BASE_ID } from "../src/gui/ids.ts";

const here = new URL(".", import.meta.url);
const hostBin = new URL("../../../target/debug/clausters-gui", here).pathname;
const wsPort = 57988; // out of the default range; parallel-test friendly
const udpPort = 57989; // the host front's UDP port, moved off 57210 likewise

const hasHost = await access(hostBin).then(() => true, () => false);

await loadCore();

/**
 * Starts a headless host and drives it through a connected `GuiHost`,
 * stopping both afterwards.
 */
async function withHost(body: (gui: GuiHost) => Promise<void>): Promise<void> {
    const host = spawnChild(hostBin, [
        "--headless", "--no-tcp", "--port", String(udpPort), "--ws", String(wsPort),
    ]);
    try {
        // The host binds the WS listener during boot; retry until it is up.
        let connection: OscWsInterface | null = null;
        for (let i = 0; i < 50 && !connection; i++) {
            connection = await OscWsInterface.open(`ws://127.0.0.1:${wsPort}`)
                .catch(() => null);
            if (!connection) await sleep(100);
        }
        assert.ok(connection, "host WS endpoint never came up");
        const gui = new GuiHost({ connection });
        try {
            await body(gui);
        } finally {
            gui.stop();
            connection.close();
        }
    } finally {
        // the next test's host binds the same port
        await host.stop();
    }
}

/** The reference panel: a named control per kind, ids left to the client. */
const controlPanel = () =>
    window(
        { title: "ws front", w: 480, h: 320, layout: "col" },
        label("driven from TypeScript"),
        panel(
            { layout: "row" },
            knob({ name: "freq", label: "freq", min: 50.0, max: 2000.0, value: 220.0 }),
            slider({ name: "cutoff", label: "cutoff", min: 20.0, max: 20000.0, value: 800.0 }),
        ),
        waveform({ name: "view", data: [0.0, 0.5, -0.5], baseBucket: 64 }),
    );

test("GuiHost: a built panel defines, queries and frees on a native host", {
    skip: !hasHost,
}, async () => {
    await withHost(async (gui) => {
        const tree = controlPanel();
        const win = gui.open(tree);

        // Every id-less widget was assigned out of the client's recycling
        // window, and the names resolve to them. The ids ride in the document
        // that went out; the tree that was written is left as it was written,
        // which is what lets one view open twice.
        assert.ok(win.id >= BASE_ID, `window id ${win.id} is below the base`);
        assert.deepEqual(win.names(), ["cutoff", "freq", "view"]);
        const freq = win.widget("freq");
        assert.ok(freq.id >= BASE_ID, `widget id ${freq.id} is below the base`);
        assert.equal(tree.children?.[1]?.children?.[0]?.id, undefined);

        // The host holds what was sent -- a `/gui_query` round trip.
        const info = await freq.query();
        assert.equal(info.type, "knob");
        assert.equal(info.props.label, "freq");
        assert.equal(info.props.value, 220.0);
        const view = await win.widget("view").query();
        assert.equal(view.type, "signal");
        assert.equal(view.props.view, "trace");

        // A live edit, read back.
        freq.set({ value: 440.0, label: "pitch" });
        const moved = await freq.query();
        assert.equal(moved.props.value, 440.0);
        assert.equal(moved.props.label, "pitch");

        // Binding and unbinding a widget leaves it addressable (the value
        // path itself needs a gesture -- that is `tests/gui.html`).
        freq.bind("/node_set", 1000, "freq");
        freq.unbind();
        assert.equal((await freq.query()).type, "knob");

        // Closing the window frees the whole subtree on the host: a query
        // still answers, with the empty type that means "no such widget".
        win.close();
        assert.equal((await freq.query()).type, "");
        assert.equal((await win.query()).type, "");
    });
});

test("GuiHost: the application door answers by seq, and says what it cannot do", {
    skip: !hasHost,
}, async () => {
    await withHost(async (gui) => {
        await assert.rejects(gui.openApp("nothing"), RangeError, "no such application");
        const win = gui.open(controlPanel());
        await assert.rejects(gui.callApp(win, { query: "transport" }, 5.0),
            /holds no application/, "a window no application holds");
        win.close();
    });
});

test("GuiHost: a theme is its file, laid on a scope and read back", {
    skip: !hasHost && "GUI host binary not built",
}, async () => {
    const theme = Theme.parse(
        'name = "Harbor"\n[theme]\naccent = "#4cc7f2"\n[light]\nplayhead = "#b45309"',
    );
    assert.deepEqual(Theme.parse(theme.text()), theme);
    assert.throws(() => Theme.parse('look = "dusk"'), /dusk/);
    await withHost(async (gui) => {
        const before = await gui.style();
        assert.equal(before.look, "dark");
        const laid = await gui.layTheme(theme, "multitrack");
        assert.equal(laid.name, "Harbor");
        assert.equal(laid.theme.accent, "#4cc7f2");
        assert.deepEqual((await gui.style()).theme, before.theme, "the others stay");
        const back = await gui.layTheme(null, "multitrack");
        assert.equal(back.name, null);
        assert.equal(back.theme.accent, before.theme.accent);
        await assert.rejects(gui.layTheme("no such theme"), /no theme is called/);
    });
});

test("GuiHost: the preferences are read and chosen whole or not at all", {
    skip: !hasHost,
}, async () => {
    await withHost(async (gui) => {
        // a headless host keeps none: every preference is its application's
        assert.equal((await gui.preferences()).audio.rms, true);
        const after = await gui.setPreferences({ audio: { rms: false }, notes: { snap: false } });
        assert.equal(after.audio.rms, false);
        assert.equal(after.notes.snap, false);
        await assert.rejects(gui.setPreferences({ audio: { rms: true, view: "sideways" } }), RangeError);
        assert.equal((await gui.preferences()).audio.rms, false, "nothing changed");
        await gui.setPreferences({ audio: { rms: null } });
        assert.equal((await gui.preferences()).audio.rms, true, "given back");
    });
});

test("GuiHost: a client that goes lets go of its applications' windows", {
    skip: !hasHost,
}, async () => {
    await withHost(async (gui) => {
        const held = async (window: number) =>
            (await gui.appWindows()).find((w) => w.window === window)?.held;
        const letGo = async (window: number) => {
            for (let i = 0; i < 50; i++) {
                if ((await held(window)) === false) return true;
                await sleep(50);
            }
            return false;
        };
        // a handle that stops lets go of what it holds, its connection open
        const stopping = await OscWsInterface.open(`ws://127.0.0.1:${wsPort}`);
        const other = new GuiHost({ connection: stopping });
        const first = await other.openApp("multitrack", { title: "stopped" });
        assert.equal(await held(first), true);
        other.stop();
        assert.ok(await letGo(first), "let go of as the handle stopped");
        stopping.close();
        // a connection that closes is heard going, and its windows let go of
        const closing = await OscWsInterface.open(`ws://127.0.0.1:${wsPort}`);
        const gone = new GuiHost({ connection: closing });
        const second = await gone.openApp("multitrack", { title: "gone" });
        assert.equal(await held(second), true);
        closing.close();
        assert.ok(await letGo(second), "let go of as its connection closed");
    });
});

test("GuiHost: activity answers what a window costs, and nothing for a closed one", {
    skip: !hasHost,
}, async () => {
    await withHost(async (gui) => {
        const win = gui.open(controlPanel());
        const activity = await gui.activity(win);
        assert.equal(activity.ticks, 0, "a still panel is not ticked");
        assert.deepEqual(activity.demand, [], "and has no recurring work");
        for (const key of ["whole", "live", "still", "clock_queries", "fetched_bytes", "streamed"]) {
            assert.equal(typeof activity[key], "number", key);
        }
        win.close();
        assert.deepEqual(await gui.activity(win.id), {}, "no such window");
    });
});

test("GuiHost: a profile is what moved in a window over a span", {
    skip: !hasHost,
}, async () => {
    await withHost(async (gui) => {
        const win = gui.open(controlPanel());
        const profile = await gui.profile(win, 0.2);
        assert.ok(Number(profile.seconds) >= 0.2, "the span as this client measured it");
        assert.equal(profile.ticks, 0, "a still panel is not ticked");
        for (const key of ["layout_us", "build_us", "upload_us", "encode_us", "present_us",
            "uploaded_bytes", "placed"]) {
            assert.equal(typeof profile[key], "number", key);
        }
        assert.equal(formatWindowProfile(profile).split("\n")[0].slice(0, 22), "window profile over 0.");
        win.close();
        assert.deepEqual(await gui.profile(win.id, 0), {}, "no such window");
    });
});

test("GuiHost: a redefine replaces the tree under the same root", {
    skip: !hasHost,
}, async () => {
    await withHost(async (gui) => {
        const first = gui.open(controlPanel());
        const oldCutoff = first.widget("cutoff").id;

        // Re-defining the same root replaces its subtree on the host (and
        // returns the old ids to this client's pool): the old widgets are
        // gone, the new ones are the live ones.
        const second = gui.define(first.id, controlPanel());
        assert.equal(second.id, first.id);
        assert.notEqual(second.widget("cutoff").id, oldCutoff);
        assert.equal((await gui.query(oldCutoff)).type, "");
        second.widget("cutoff").set({ value: 1200.0 });
        assert.equal((await second.widget("cutoff").query()).props.value, 1200.0);

        // One window is one handle: the redraw refreshes the map in place, so
        // the reference taken before it still resolves names to live ids. A
        // second handle would leave the caller addressing widgets the redraw
        // returned to the pool -- which is how an editor redrawing its window
        // silently killed the transport bar beside it (`gui_daw.py`).
        assert.equal(second, first);
        assert.equal(first.widget("cutoff").id, second.widget("cutoff").id);
        gui.closeAll();
    });
});

test("GuiHost: the window root is a widget, and freeing it is not closing it", () => {
    // No live host: what is under test is the *client's* three verbs on the
    // window root -- the reference client has them and this one had none.
    const sent: string[] = [];
    const gui = new GuiHost({
        connection: {
            send: (packet: Uint8Array) => {
                for (const { addr } of decodePacket(packet)) sent.push(addr);
            },
            addReply: () => {},
            removeReply: () => {},
        } as unknown as Connection,
    });

    const win = gui.open(window({ title: "before" }, button({ name: "go" })));
    sent.length = 0;

    // `set` reaches the root itself, where `widget(name).set` reaches inside.
    win.set({ title: "after" });
    assert.deepEqual(sent, ["/gui_set"]);

    // `handle()` is the root as an ordinary widget, so the same props travel
    // by the same door.
    sent.length = 0;
    win.handle().set({ title: "again" });
    assert.deepEqual(sent, ["/gui_set"]);
    assert.equal(win.handle().id, win.id);

    // `names()` is the reference's spelling; it was `widgetNames()` here.
    assert.deepEqual(win.names(), ["go"]);

    // And `free` is the other half of the pair `close` was standing in for.
    sent.length = 0;
    win.free();
    assert.deepEqual(sent, ["/gui_free"]);
});

test("GuiHost: a number is never narrowed on the way to the host", () => {
    // A frame of a take of hours arrives whole: a fraction rides as a double
    // and an integer past what an int32 counts as a long, where a float kept
    // it to 256 frames and an int32 wrapped it.
    const packets: Uint8Array[] = [];
    const gui = new GuiHost({
        connection: {
            send: (packet: Uint8Array) => packets.push(packet),
            addReply: () => {},
            removeReply: () => {},
        } as unknown as Connection,
    });
    const day = 24 * 3600 * 48_000;
    gui.set(5, { cursor: day + 1, view_start: day + 0.5, flag: true });
    const packet = packets.at(-1)!;
    assert.ok(new TextDecoder().decode(packet).includes(",ishsdsi"), "the tags");
    assert.deepEqual(decodePacket(packet)[0]!.args, [5, "cursor", day + 1, "view_start", day + 0.5, "flag", 1]);
});

test("GuiHost: a redraw keeps a named widget's handler", () => {
    // No live host: what is under test is this client's own bookkeeping. A
    // redefine takes fresh ids from the pool, so a callback kept under the old
    // id would be orphaned -- or fire for whatever widget inherited that
    // number. A callback belongs to the widget the *name* points at.
    // The carrier is a stub that only remembers the reply listener, so an
    // event can be delivered exactly as the host would deliver one.
    let deliver: ((packet: Uint8Array) => void) | undefined;
    const gui = new GuiHost({
        connection: {
            send: () => {},
            addReply: (fn: (packet: Uint8Array) => void) => {
                deliver = fn;
            },
            removeReply: () => {},
        } as unknown as Connection,
    });
    const event = (id: number, value: number) =>
        deliver!(encodeMessage("/gui_event", [["i", id], ["i", 1], ["i", 0], ["i", value]]));

    const fired: unknown[] = [];
    const win = gui.open(window({}, button({ name: "play" }), button({ name: "stop" })));
    win.widget("play").onEvent((...args) => fired.push(args[0]));
    const oldPlay = win.widget("play").id;

    gui.define(win.id, window({}, button({ name: "play" }), button({ name: "stop" })));
    assert.notEqual(win.widget("play").id, oldPlay);

    event(win.widget("play").id, 1);
    assert.deepEqual(fired, [1], "the handler followed the name onto the new id");

    fired.length = 0;
    event(oldPlay, 1);
    assert.deepEqual(fired, [], "the recycled id answers for nobody");
});

// ---- what the hand did, as against what the widget is worth ----------------

/** A client with no live host, and the door an event arrives through. */
function stubbed(): { gui: GuiHost; tag: (id: number, tag: string) => void;
    value: (id: number, v: number) => void } {
    let deliver: ((packet: Uint8Array) => void) | undefined;
    const gui = new GuiHost({
        connection: {
            send: () => {},
            addReply: (fn: (packet: Uint8Array) => void) => {
                deliver = fn;
            },
            removeReply: () => {},
        } as unknown as Connection,
    });
    return {
        gui,
        tag: (id, t) =>
            deliver!(encodeMessage("/gui_event", [["i", id], ["i", 1], ["i", 0], ["s", t]])),
        value: (id, v) =>
            deliver!(encodeMessage("/gui_event", [["i", id], ["i", 1], ["i", 0], ["i", v]])),
    };
}

test("GuiHost: the three interface verbs route by tag", () => {
    const { gui, tag } = stubbed();
    const win = gui.open(window({}, button({ name: "go", label: "go" })));
    const seen: string[] = [];
    win.widget("go").onPress(() => seen.push("press"));
    win.widget("go").onRelease(() => seen.push("release"));
    win.widget("go").onClick(() => seen.push("click"));
    const id = win.widget("go").id;
    for (const t of ["press", "release", "click"]) tag(id, t);
    assert.deepEqual(seen, ["press", "release", "click"]);
});

test("GuiHost: a press the hand slid off never reaches onClick", () => {
    // The cancellation: the host reports the release and not the click, so the
    // command simply does not run.
    const { gui, tag } = stubbed();
    const win = gui.open(window({}, button({ name: "go", label: "go" })));
    const ran: string[] = [];
    win.widget("go").onClick(() => ran.push("clicked"));
    win.widget("go").onRelease(() => ran.push("released"));
    const id = win.widget("go").id;
    tag(id, "press");
    tag(id, "release");
    assert.deepEqual(ran, ["released"], "the press was abandoned, so nothing was commanded");
});

test("GuiHost: onEvent is the raw stream and still sees everything", () => {
    // The two vocabularies are additive: a script may read the value, the
    // hand's events, or both on one widget.
    const { gui, tag, value } = stubbed();
    const win = gui.open(window({}, button({ name: "go", label: "go" })));
    const raw: unknown[] = [];
    const clicks: number[] = [];
    win.widget("go").onEvent((...args) => raw.push(args[0]));
    win.widget("go").onClick(() => clicks.push(1));
    const id = win.widget("go").id;
    value(id, 1);
    tag(id, "click");
    assert.deepEqual(raw, [1, "click"]);
    assert.deepEqual(clicks, [1]);
});

test("GuiHost: a redraw keeps the interface handlers", () => {
    // A callback belongs to the widget the *name* points at, so a redrawn
    // window is not a button that stopped working.
    const { gui, tag } = stubbed();
    const win = gui.open(window({}, button({ name: "go", label: "go" })));
    const ran: number[] = [];
    win.widget("go").onClick(() => ran.push(1));
    const before = win.widget("go").id;
    gui.define(win.id, window({}, button({ name: "go", label: "go again" })));
    assert.notEqual(win.widget("go").id, before, "a redraw takes fresh ids, which is the point");
    tag(win.widget("go").id, "click");
    assert.deepEqual(ran, [1]);
});

test("GuiHost: the three verbs clear with null", () => {
    const { gui, tag } = stubbed();
    const win = gui.open(window({}, button({ name: "go", label: "go" })));
    const ran: number[] = [];
    win.widget("go").onClick(() => ran.push(1));
    win.widget("go").onClick(null);
    tag(win.widget("go").id, "click");
    assert.deepEqual(ran, []);
});

test("GuiHost: a hand-picked id is kept, and an unknown widget answers empty", {
    skip: !hasHost,
}, async () => {
    await withHost(async (gui) => {
        gui.open(window({}, knob({ id: 7, label: "manual", value: 0.5 })), { id: 1 });
        const info = await gui.query(7);
        assert.equal(info.type, "knob");
        assert.equal(info.props.label, "manual");
        // Nothing was ever defined under this id.
        assert.equal((await gui.query(4242)).type, "");
    });
});

test("GuiHost: a typeface a host cannot read leaves it drawing", {
    skip: !hasHost,
}, async () => {
    await withHost(async (gui) => {
        gui.open(window({}, label("hello", { id: 7 })), { id: 1 });
        // `/gui_font` carries the bytes and no id: a face is the host's, not a
        // window's. Junk is refused the way a build with no rasterizer refuses
        // a real face -- a log, not a failure -- so the window is still there
        // and still answering afterwards.
        gui.font(new Uint8Array([0, 1, 0, 0, 110, 111]));
        assert.equal((await gui.query(7)).type, "label");
    });
});

test("GuiHost: a verb a script asks for reaches the window's owner as the window would tell it", {
    skip: !hasHost,
}, async () => {
    await withHost(async (gui) => {
        gui.open(window({}, label("hello", { id: 7 })), { id: 1 });
        const told: unknown[][] = [];
        const off = gui.onMessage((msg) => {
            if (msg.addr === "/gui_event") told.push(msg.args);
        });
        // `make_coffee` is no verb the host performs, so it is the owner's: the
        // same `/gui_event` its key would send, here to the script that asked.
        await gui.verb(1, "make_coffee", 5.0);
        for (let i = 0; i < 50 && told.length === 0; i++) await sleep(20);
        off();
        assert.ok(
            told.some((args) => args.includes("make_coffee")),
            `the owner is told: ${JSON.stringify(told)}`,
        );
    });
});

test("GuiHost: a verb the host refuses rejects with its reason", {
    skip: !hasHost,
}, async () => {
    // The Python twin is `test_gui_host.py::
    // test_a_verb_the_window_refused_raises_its_reason`.
    await withHost(async (gui) => {
        await assert.rejects(gui.verb(99, "select_all", 5.0), (error: unknown) =>
            error instanceof RangeError && error.message.includes("no such window"));
    });
});

// ---- what a caller sequences on: `closed`, and `wait` ----------------------

test("GuiHost: a window says whether it is closed, and wait resolves when it is", async () => {
    // The page's half of the reference client's `wait`. There a *script* must
    // not exit while a window is on screen and the call blocks a thread; a page
    // never exits and must never block, so the same verb is a promise. What both
    // say is "tell me when the window is gone".
    let deliver: ((packet: Uint8Array) => void) | undefined;
    const gui = new GuiHost({
        connection: {
            send: () => {},
            addReply: (fn: (packet: Uint8Array) => void) => {
                deliver = fn;
            },
            removeReply: () => {},
        } as unknown as Connection,
    });

    const win = gui.open(window({}, button({ name: "go" })));
    assert.equal(win.closed, false);

    const waited = win.wait();
    const all = gui.wait();
    deliver!(encodeMessage("/gui_closed", [["i", win.id]]));
    assert.equal(await waited, true);
    assert.equal(await all, true, "the last window of the host went with it");
    assert.equal(win.closed, true);

    // Nothing open: it answers at once rather than waiting for a close that
    // cannot come.
    assert.equal(await gui.wait(), true);
});

test("GuiHost: a bounded wait answers false while the window is still there", async () => {
    const gui = new GuiHost({
        connection: {
            send: () => {},
            addReply: () => {},
            removeReply: () => {},
        } as unknown as Connection,
    });
    const win = gui.open(window({}, button({ name: "go" })));
    assert.equal(await win.wait(0.05), false);
    assert.equal(win.closed, false);
});

test("GuiHost: closing a window from the page resolves what was waiting", async () => {
    const gui = new GuiHost({
        connection: {
            send: () => {},
            addReply: () => {},
            removeReply: () => {},
        } as unknown as Connection,
    });
    const win = gui.open(window({}, button({ name: "go" })));
    const waited = win.wait();
    win.close();
    assert.equal(await waited, true, "`close` is a close like any other");
});

test("GuiHost: a client that stops reaches no window, and what waited returns", async () => {
    // A session's close stops its host client; a read-out ticking on one of
    // its windows must see the window gone rather than query a closed server.
    const gui = new GuiHost({
        connection: {
            send: () => {},
            addReply: () => {},
            removeReply: () => {},
        } as unknown as Connection,
    });
    const win = gui.open(window({}, button({ name: "go" })));
    const waited = gui.wait();
    gui.stop();
    assert.equal(await waited, true);
    assert.equal(win.closed, true);
});

test("GuiHost: an owner of data is handed a message before the widget handles", () => {
    // The order the reference client's `deliver` fixes: an editor plugs in
    // through `onMessage` and applies the edit, and a script's `onEvent` on the
    // same widget must see the structure as the gesture left it.
    let deliver: ((packet: Uint8Array) => void) | undefined;
    const gui = new GuiHost({
        connection: {
            send: () => {},
            addReply: (fn: (packet: Uint8Array) => void) => {
                deliver = fn;
            },
            removeReply: () => {},
        } as unknown as Connection,
    });
    const order: string[] = [];
    const win = gui.open(window({}, button({ name: "go" })));
    gui.onMessage(() => order.push("subscriber"));
    win.widget("go").onEvent(() => order.push("handle"));
    deliver!(encodeMessage("/gui_event",
        [["i", win.widget("go").id], ["i", 1], ["i", 0], ["i", 1]]));
    assert.deepEqual(order, ["subscriber", "handle"]);
});

/** A handle on a carrier that keeps what is sent and hands over what it is given. */
function recorded(): {
    gui: GuiHost;
    sent: { addr: string; args: unknown[] }[];
    deliver: (addr: string, ...args: MsgArg[]) => void;
} {
    const sent: { addr: string; args: unknown[] }[] = [];
    let listener: ((packet: Uint8Array) => void) | null = null;
    const gui = new GuiHost({
        connection: {
            send: (packet: Uint8Array) => sent.push(...decodePacket(packet)),
            addReply: (f: (packet: Uint8Array) => void) => { listener = f; },
            removeReply: () => {},
        } as unknown as Connection,
    });
    return { gui, sent, deliver: (addr, ...args) => listener!(encodeMessage(addr, args.map(oscArg))) };
}

/** The document of the last `/gui_def` among `sent`. */
const lastDef = (sent: { addr: string; args: unknown[] }[]): GuiNode =>
    JSON.parse(String(sent.filter((m) => m.addr === "/gui_def").at(-1)!.args[1])) as GuiNode;

test("param: a def lists the parameters its props name", () => {
    const { gui, sent } = recorded();
    const level = param(0.5, { min: 0.0, max: 2.0, label: "level" });
    gui.open(window({}, knob(level), slider(level, { max: 1.0 }),
        waveform({ data: [0.0], max: level })));
    const tree = lastDef(sent);
    const [listed] = tree.params as Record<string, unknown>[];
    const id = listed!.id as number;
    assert.deepEqual(listed, { id, value: 0.5, min: 0.0, max: 2.0, label: "level" });
    const [dial, fader, wave] = tree.children as GuiNode[];
    assert.deepEqual([dial!.value, fader!.value], [{ param: id }, { param: id }]);
    assert.deepEqual((wave!.axes as { y: { max: unknown } }).y.max, { param: id });
    assert.equal(dial!.max, undefined, "what it does not say is the parameter's");
    assert.equal(fader!.max, 1.0);
    assert.ok(sent.some((m) => m.addr === "/gui_set" && m.args[0] === id && m.args[1] === "answers"));
    // another window over it shows the value it has by then, under one id
    level.value = 0.75;
    gui.open(window({}, knob(level)));
    assert.deepEqual((lastDef(sent).params as Record<string, unknown>[])[0]!.id, id);
    assert.equal((lastDef(sent).params as Record<string, unknown>[])[0]!.value, 0.75);
    level.free();
    assert.deepEqual([sent.at(-1)!.addr, sent.at(-1)!.args[0]], ["/gui_free", id]);
});

test("param: a view opened twice has a page of its own in each", () => {
    const { gui, sent } = recorded();
    const book = tabs({ titles: ["A", "B"], index: 1 }, label("one"), label("two"));
    gui.open(window({}, book, book));
    const tree = lastDef(sent);
    const pages = (tree.children as GuiNode[]).map((copy) => {
        const [strip, shown] = copy.children as GuiNode[];
        assert.equal(strip!.view, "tabs");
        assert.deepEqual(strip!.options, ["A", "B"]);
        assert.equal(shown!.flow, "stack");
        assert.deepEqual(strip!.index, shown!.index);
        return (strip!.index as { param: number }).param;
    });
    assert.notEqual(pages[0], pages[1]);
    assert.deepEqual((tree.params as { value: number }[]).map((p) => p.value), [1, 1]);
    assert.throws(() => toJson(book), /names a parameter with no id/);
    assert.throws(
        () => tabs({ titles: ["A", "B"] }, label("one")),
        /one title per page/,
    );
    // one the script holds is the same page wherever it is
    const page = param(0);
    gui.open(window({}, pager({ index: page }, label("x"), label("y")),
        stack({ index: page }, label("x"))));
    assert.equal((lastDef(sent).params as unknown[]).length, 1);
});

test("param: a handler is the owner, and every report is answered", async () => {
    const { gui, sent, deliver } = recorded();
    const level = param(0.5);
    gui.open(window({}, knob(level)));
    const id = (lastDef(sent).params as { id: number }[])[0]!.id;
    const seen: [string, string, unknown][] = [];
    level.onChange((change) => {
        seen.push([change.phase, change.by, change.value]);
        level.value = Math.round(Number(level.value) * 4) / 4;
    });
    sent.length = 0;
    const said = async (seq: number, ...payload: MsgArg[]) => {
        deliver("/gui_event", ["i", id], ["i", seq], ["i", 0], ...payload);
        await sleep(5);
    };
    await said(1, "begin", ["i", 1001]);
    await said(2, 0.625);
    await said(3, 0.75);
    await said(4, "end", ["i", 1001]);
    assert.deepEqual(seen, [
        ["begin", "hand", 0.5], ["change", "hand", 0.625], ["change", "hand", 0.75],
        ["end", "hand", 0.75]]);
    const answers = sent.map((m) => [m.addr, ...m.args]);
    assert.deepEqual(answers.slice(0, 2), [["/gui_set", id, "value", 0.5], ["/gui_ack", 1]]);
    assert.deepEqual(answers.slice(2, 4), [["/gui_set", id, "value", 0.75], ["/gui_ack", 2]]);
    assert.deepEqual(answers[4], ["/gui_ack", 3], "taken as it was reported");
    // a script's value is a change too, and never calls itself
    level.value = 0.3;
    assert.deepEqual(seen.at(-1), ["change", "script", 0.3]);
    assert.equal(level.value, 0.25);
});

test("param: it is bound to a control of a node, or to an address", () => {
    const { gui, sent } = recorded();
    const freq = param(control("freq", 220.0, { min: 110.0, max: 880.0 }));
    const win = gui.open(window({}, knob(freq), slider(freq)));
    const { id, label: name, max } = (lastDef(sent).params as Record<string, unknown>[])[0]!;
    assert.deepEqual([name, max], ["freq", 880.0]);
    sent.length = 0;
    win.bind(1000);
    freq.bind({ id: 1001 }).bind(1002, "detune").bind("/bus_set", 3);
    assert.deepEqual(sent.map((m) => [m.addr, ...m.args]), [
        ["/gui_bind", id, "server", "/node_set", 1000, "freq"],
        ["/gui_bind", id, "server", "/node_set", 1001, "freq"],
        ["/gui_bind", id, "server", "/node_set", 1002, "detune"],
        ["/gui_bind", id, "server", "/bus_set", 3],
    ]);
    assert.throws(() => param(0.5).bind(1000), /one control of a node/);
});

test("param: of what waits, the newest value is the one handed on", async () => {
    const { gui, sent, deliver } = recorded();
    const level = param(0.0);
    gui.open(window({}, knob(level)));
    const id = (lastDef(sent).params as { id: number }[])[0]!.id;
    const seen: [string, unknown][] = [];
    level.onChange((change) => seen.push([change.phase, change.value]));
    const say = (seq: number, ...payload: MsgArg[]) =>
        deliver("/gui_event", ["i", id], ["i", seq], ["i", 0], ...payload);
    say(1, "begin", ["i", 5]);
    say(2, 0.25);
    say(3, 0.5);
    say(4, "end", ["i", 5]);
    say(5, 0.75);
    assert.deepEqual(seen, [], "until the turn ends");
    await sleep(20);
    assert.deepEqual(seen, [["begin", 0.0], ["change", 0.5], ["end", 0.5], ["change", 0.75]]);
});

test("GuiHost: a handle on a carrier handed to it renews the windows it holds", async (t) => {
    // No live host: the host's half (a client on UDP that stops renewing is
    // let go of) is the host's own test; this is the client's, which renews
    // while it holds a window and stops once it holds none.
    await loadCore();
    t.mock.timers.enable({ apis: ["setInterval"] });
    const sent: string[] = [];
    let listener: ((packet: Uint8Array) => void) | null = null;
    const answer = (seq: number, value: unknown) =>
        queueMicrotask(() =>
            listener?.(encodeMessage("/gui_app_reply", [["i", seq], ["s", JSON.stringify({ ok: value })]])),
        );
    const gui = new GuiHost({
        connection: {
            send: (packet: Uint8Array) => {
                for (const { addr, args } of decodePacket(packet)) {
                    sent.push(addr);
                    if (addr === "/gui_app_open") answer(Number(args[0]), { window: 7 });
                    if (addr === "/gui_app_release") answer(Number(args[0]), {});
                }
            },
            addReply: (fn: (packet: Uint8Array) => void) => {
                listener = fn;
            },
            removeReply: () => {},
        } as unknown as Connection,
    });
    const renewals = () => sent.filter((addr) => addr === "/gui_app_renew").length;
    const window = await gui.openApp("multitrack", { title: "held" });
    assert.equal(window, 7);
    t.mock.timers.tick(RENEW_EVERY * 1000 * 2);
    assert.equal(renewals(), 2, "renewed while it holds the window");
    await gui.releaseApp(window);
    t.mock.timers.tick(RENEW_EVERY * 1000 * 3);
    assert.equal(renewals(), 2, "holding nothing, it stops renewing");
    gui.stop();
});

test("GuiHost: an open waits for its file as long as it takes", async (t) => {
    // No live host: what is held is that the client puts no limit on an open,
    // which is answered once the takes nobody measured are read whole.
    await loadCore();
    t.mock.timers.enable({ apis: ["setTimeout"] });
    let listener: ((packet: Uint8Array) => void) | null = null;
    const gui = new GuiHost({
        connection: {
            send: () => {},
            addReply: (fn: (packet: Uint8Array) => void) => {
                listener = fn;
            },
            removeReply: () => {},
        } as unknown as Connection,
    });
    const late = gui.openApp("multitrack", { path: "long.json" });
    const limited = assert.rejects(gui.openApp("multitrack", {}, 5.0), /within 5s/);
    t.mock.timers.tick(600_000);
    await limited;
    listener!(encodeMessage("/gui_app_reply", [["i", 1], ["s", JSON.stringify({ ok: { window: 9 } })]]));
    assert.equal(await late, 9);
    gui.stop();
});
