// `GuiHost` -- the client object that drives a GUI host (mirrors
// `clausters/gui/host.py`). The page's *own* host is `./page.ts`.
//
// The GUI host is a *sibling OSC front* of the audio server: the same
// encoding over the same carriers, only the vocabulary is `/gui_*`. So
// `GuiHost` sits on the very same `Connection` seam the audio `Server` does
// and never names a transport itself. Two carriers reach a host from a page:
//
// - `pageGuiConnection()` -- the **in-page host**: the `clausters-gui` wasm
//   running on this page's canvas, reached through the `guiHost()` singleton's
//   binding bridge (`feed` in, `poll` out). No process, no socket.
// - `OscWsInterface.open("ws://host:57220")` -- a **native** `clausters-gui --ws`
//   host, the browser's path into a desktop window.
//
// Keep the split the Python client keeps: building the GuiDef tree (see
// `./guidef.ts`) is host-agnostic; only this object talks to a host.
//
// **Nothing pumps.** Where the Python client drains the host's messages from
// the script's loop, the browser pushes: this object subscribes to the
// connection's reply stream once and routes `/gui_event`/`/gui_closed` to the
// handle callbacks as they arrive, while `query` resolves a promise. The
// "never block the clock" discipline of the reference client is here simply
// the language.

import { sentPath } from "../base/files.ts";
import { area } from "../base/log.ts";
import { decodePacket, encodeMessage, oscArg } from "../base/osc.ts";
import type { MsgArg, OscMessage } from "../base/osc.ts";
import { encodeImmediateBundle } from "../base/osc.ts";
import type { Connection } from "../base/connection.ts";
import { OscWsInterface, portConnection } from "../base/connection.ts";
import { defaultLinks } from "../base/links.ts";

/**
 * The link to its page's GUI host a worker's starter left it, when this realm
 * is a worker of that kind (no document): what the default transport reaches.
 */
function workerGuiLink(): MessagePort | null {
    if (typeof document !== "undefined") return null;
    return defaultLinks()?.gui ?? null;
}
import { AppClock } from "../base/appclock.ts";
import { CaptureError, CommandError, ReplyTimeout } from "../errors.ts";
import { formatNumber } from "../defs/info.ts";
import { formatFixed } from "../base/format.ts";
import { toJson, view, View } from "./guidef.ts";
import type { Source } from "./guidef.ts";
import type { GuiNode } from "./guidef.ts";
import { GuiIdAllocator } from "./ids.ts";
import { _namedAxes, _phaseOf, Param } from "./param.ts";
import type { ParamValue } from "./param.ts";
import { Theme } from "./theme.ts";
import type { ThemeData } from "./theme.ts";
import type { IdShare } from "../base/ids.ts";
import { WidgetHandle, WindowHandle } from "./handle.ts";
import type { EventArgs } from "./handle.ts";
import { canvasIn, newCanvas, newGuiHost, pageGuiConnection, pageGuiIfUp } from "./page.ts";
import { loadCore } from "../base/core.ts";
import { editingMoot } from "../core/clausters_core_web.js";
import { _projectAt, Project } from "../project.ts";
import type { ClaustersServer } from "../engine/server.ts";
import { ambientHost, setAmbientHost } from "./ambient.ts";
import type { ClaustersGui, PageGuiConnection, Stage } from "./page.ts";

// The page's own host -- the singleton, its canvases and the carrier over it --
// lives in `./page.ts` so the component run time can load it without this
// module and the GuiDef builders behind it. Re-exported here, where callers
// have always found it.
export { guiHost, newGuiHost, pageGuiConnection } from "./page.ts";
/**
 * This area's logger -- every command sent to the GUI host and every event from
 * it. Silent unless `CLAUSTERS_LOG=gui` (or `watch("gui")`).
 */
const log = area("gui");

export type { ClaustersGui, EventListener, PageGuiConnection, Stage } from "./page.ts";

/**
 * The GUI host's default OSC port, UDP and TCP alike -- clear of the audio
 * server's family (57110/57120).
 */
export const DEFAULT_PORT = 57210;

/**
 * The GUI host's default **WebSocket** port (`clausters-gui --ws`), the only
 * network carrier a browser can use.
 */
export const DEFAULT_WS_PORT = 57220;

/** Where a handle looks for a `clausters-gui --ws` host when it names no address. */
const DEFAULT_WS_URL = `ws://127.0.0.1:${DEFAULT_WS_PORT}`;

/**
 * Where a handle's GUI host is. The reference client's `transport`, with the
 * values a browser has: the wasm host in this tab, or a native
 * `clausters-gui --ws` over a socket.
 */
export type GuiTransportName = "page" | "ws";

/**
 * Seconds between two of a handle's `/gui_app_renew`: a third of the time the
 * host holds a client's windows on UDP after it last renewed, so a lost
 * datagram or two lets go of nothing. The reference client's `RENEW_EVERY`.
 */
export const RENEW_EVERY = 10.0;

/**
 * The environment variable an application names its own host in, for the
 * sessions it starts: a client there attaches to that host rather than
 * opening one, so the session's windows open in the application's window
 * ({@link namedHost}). It holds an address per carrier the host listens on,
 * separated by spaces -- `udp://host:port` (whose port takes TCP as well) and
 * `ws://host:port` -- and each client takes the one it speaks.
 */
export const HOST_VARIABLE = "CLAUSTERS_GUI_HOST";

/**
 * **How long an attach waits for the host the environment names**, in
 * seconds. That host is the application's that started this session, so it
 * is there: it may only be busy (starting up, reading a project) when the
 * session first asks, and the session waits for it rather than finding no
 * host. A host that went away is still told, after this long.
 */
export const NAMED_HOST_TIMEOUT = 10.0;

/**
 * The host the environment names ({@link HOST_VARIABLE}), as the `ws://`
 * address this client reaches it at, or `null` when it names none -- and
 * always in a page, which has no environment. The reference client's
 * `named_host`, which takes the `udp://` one.
 */
export function namedHost(): string | null {
    const env = (globalThis as { process?: { env?: Record<string, string | undefined> } })
        .process?.env;
    for (const spec of (env?.[HOST_VARIABLE] ?? "").split(/\s+/)) {
        if (spec.startsWith("ws://") || spec.startsWith("wss://")) return spec;
    }
    return null;
}

/** What {@link GuiHost} is built with -- the reference's constructor, page-shaped. */
export interface GuiHostOptions {
    /** Where the host is; `"page"` (the default) or `"ws"`. */
    transport?: GuiTransportName;
    /** The `clausters-gui --ws` address, when `transport` is `"ws"`. */
    url?: string;
    /**
     * *Which* in-page host, when it is not this page's own -- a host's address
     * in a tab, where the reference client uses a port. Read it off a handle
     * that booted one ({@link GuiHost.instanceOf}).
     */
    gui?: ClaustersGui;
    /**
     * The engine a **booted** host's audio leg is wired to, so a widget bound
     * to a node reaches the server that holds it. This is what the reference
     * client's `session.gui()` does -- it boots a host with its client leg
     * pointed at that session's server -- and here it is spelled by handing a
     * `Server`'s own engine over: `new GuiHost({ engine: server.engine })`.
     * Without it a booted host brings up an engine of its own, and nothing on
     * another server is bindable from it.
     */
    engine?: ClaustersServer | null;
    /**
     * A carrier built by hand, which wins over `transport` -- the reference
     * client's `interface=`.
     */
    connection?: Connection;
    /** This handle's slice of the widget-id space, for a shared host. */
    share?: IdShare;
}

/**
 * A widget's state as `/gui_info` reports it. An **empty** `type` means the
 * host has no such widget -- it answers either way, the way the audio server
 * replies even on a miss.
 */
export interface WidgetInfo {
    type: string;
    props: Record<string, number | string | boolean | null>;
}

/**
 * What a window costs, as `/gui_activity` reports it ({@link GuiHost.activity}):
 * counters as numbers, `visible` a boolean and `demand` the reasons it ticks.
 */
export type WindowActivity = Record<string, number | boolean | string[]>;

/**
 * What moved between two {@link GuiHost.activity} readings `seconds` apart
 * ({@link GuiHost.profile}): every counter differenced, `visible` and `demand`
 * as the second has them, and `seconds` the window.
 */
export type WindowProfile = WindowActivity;

function profileOf(first: WindowActivity, second: WindowActivity, seconds: number): WindowProfile {
    const out: WindowProfile = { seconds };
    for (const [key, value] of Object.entries(second)) {
        out[key] = typeof value === "number" ? value - Number(first[key] ?? 0) : value;
    }
    return out;
}

/**
 * The readable report {@link GuiHost.profile}'s result prints as -- the same
 * lines as the Python client's `format_window_profile`: the frames and their
 * rate, what a drawn frame cost on average by phase, and the recurring work
 * the window asked of the server.
 *
 * @param profile - the profile to render.
 */
export function formatWindowProfile(profile: WindowProfile): string {
    if (Object.keys(profile).length === 0) return "window profile: no such window";
    const n = (key: string): number => Number(profile[key] ?? 0);
    const seconds = n("seconds");
    const drawn = n("whole") + n("live") + n("scroll") + n("parts");
    const rate = seconds > 0 ? drawn / seconds : 0;
    const perFrame = (key: string): string => (drawn ? formatFixed(n(key) / drawn / 1000, 2) : "-");
    const phases = ["layout", "build", "upload", "encode", "present"];
    const wholes = n("whole");
    const demand = (profile.demand as string[] | undefined) ?? [];
    return [
        `window profile over ${formatFixed(seconds, 2)} s`,
        `  frames     ${n("whole")} whole, ${n("live")} live, ${n("scroll")} scrolled, ` +
            `${n("parts")} in parts, ${n("still")} still ` +
            `(${formatFixed(rate, 1)} drawn per s), ${n("ticks")} ticks`,
        "  per frame  " + phases.map((p) => `${p} ${perFrame(`${p}_us`)}`).join(", ") + " ms",
        `  uploaded   ${n("uploaded_bytes")} bytes, ` +
            `${wholes ? Math.floor(n("placed") / wholes) : 0} widgets placed per whole frame`,
        `  queries    clock ${n("clock_queries")}, transport ${n("transport_queries")}, ` +
            `read-back ${n("read_backs")}, tree ${n("tree_queries")}; fetched ${n("fetched_bytes")} bytes`,
        `  now        ${profile.visible ? "visible" : "hidden"}, ticking for ` +
            `${demand.length ? demand.join(", ") : "nothing"}`,
    ].join("\n");
}

/** A `/gui_activity.reply`'s key/value pairs as {@link GuiHost.activity} answers them. */
function activityOf(pairs: readonly unknown[]): WindowActivity {
    const out: WindowActivity = {};
    for (let i = 0; i + 1 < pairs.length; i += 2) {
        const key = String(pairs[i]);
        const value = pairs[i + 1];
        if (key === "demand") {
            out[key] = String(value).split(",").filter((r) => r !== "");
        } else if (key === "visible") {
            out[key] = Boolean(Number(value));
        } else {
            out[key] = Number(value);
        }
    }
    return out;
}

/**
 * A widget's readable line: `knob label=cutoff min=20 max=20000 value=800`, and
 * `(no such widget)` for the empty type the host answers a miss with.
 *
 * A free function for the reason the server's record formatters are (`defs/
 * info.ts`): the record is an interface and carries no method. The reference
 * client spells the same text in `WidgetInfo.__str__`.
 */
export function formatWidgetInfo(info: WidgetInfo): string {
    if (!info.type) return "(no such widget)";
    const shown = Object.entries(info.props)
        .map(([key, value]) =>
            `${key}=${typeof value === "number" ? formatNumber(value) : String(value)}`)
        .join(" ");
    return shown ? `${info.type} ${shown}` : info.type;
}

interface Pending {
    match: (msg: OscMessage) => boolean;
    resolve: (msg: OscMessage) => void;
    reject: (error: Error) => void;
    timer: ReturnType<typeof setTimeout> | undefined;
}

/**
 * A table of roles for {@link GuiHost.theme} or {@link GuiHost.metrics}: a
 * role's value, an application's own table under its name, or `null` for one
 * given up.
 */
export interface StyleTable<V> {
    [role: string]: V | null | { [role: string]: V | null };
}

/** The tables a host draws from, as {@link GuiHost.style} reads them. */
export interface HostStyle {
    /** The look they are in. */
    look: "dark" | "light";
    /** Every color role with its `"#rrggbb[aa]"`. */
    theme: Record<string, string>;
    /** Every size role with its logical pixels. */
    metrics: Record<string, number>;
    /** The name of the theme in force, `null` for none. */
    name: string | null;
    /** The names of the themes the user keeps. */
    themes: string[];
    /** What of a theme just laid the host could not read. */
    warnings: string[];
}

/**
 * A GuiDef property value: a scalar, or an array/table that rides as its JSON
 * string (an OSC key/value is a scalar, so that is how the wire carries one).
 */
export type PropValue =
    | number
    | string
    | boolean
    | Uint8Array
    | readonly unknown[]
    | Record<string, unknown>;

/**
 * A prop name as the wire wants it. The builders spell each one out
 * (`["window_ms", windowMs]`) because they also decide what to drop; a live
 * `set` takes a whole bag at once and has nothing to spell out, so the
 * conversion is mechanical here. Wire names are snake_case throughout
 * (`docs/gui-protocol.md`), which is what makes the round trip safe: a name
 * already in that form has no capital to convert.
 */
const wireProp = (name: string): string =>
    name.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`);

/**
 * A connection to a running GUI host -- the object that sends the GuiDefs and
 * reads the widgets back.
 */
/**
 * The interface events a widget reports -- what the **hand** did, as against
 * what the widget is worth. They arrive as a one-string payload and are the
 * only such payload, which is what tells them from a value.
 */
export const INTERFACE_EVENTS: readonly string[] = ["press", "release", "click"];

/**
 * The id `attach` probes with: no tree ever defines it (ids start at 1000), so
 * a host that is up answers with an empty type and one that is not answers
 * nothing at all.
 */
const PROBE_ID = 0;

/** **A document a quit would lose work in**, as {@link GuiHost.onQuit}'s `unsaved` hook is told it and {@link GuiHost.ownUnsaved} declares it. */
export interface UnsavedDocument {
    /** The window that holds it. */
    window: number;
    /** What it is called. */
    title: string;
}

/** The project a `/gui_project` answered. */
function projectIn(answer: unknown): Project | null {
    const { root } = answer as { root: string | null };
    return root === null ? null : new Project(root);
}

/** **One of this client's own documents**, as {@link GuiHost.onQuit}'s `save` hook is asked to save it. */
export interface OwnDocument {
    /** The window that shows it, or `null` where the client named none. */
    window: number | null;
    /** What it is called. */
    title: string;
}

/**
 * **A connection to a GUI host**: the windows, widgets and applications a
 * script opens, binds and reads, on a host this page runs (its canvas) or a
 * `clausters-gui --ws` process.
 *
 * `transport` picks the carrier: the page's own host by default, or `"ws"`
 * to a native host at `url`. `share` takes one slice of the widget-id space
 * instead of all of it, for a host with more than one client naming widgets
 * on it -- the same arrangement, and the same arithmetic, as a `Server`'s.
 * `connection` supplies a carrier built by hand instead, and then
 * `transport` is not consulted -- the same seam `Server` has.
 *
 * A session's host is `session.gui()`, which opens it once and wires it to
 * the session's server.
 */
export class GuiHost {
    // Where this handle's host is, and its address -- the constructor's
    // `transport`/`url`, kept privately so the public surface stays the verbs.
    private readonly carrierKind: GuiTransportName;
    private readonly carrierUrl: string;
    private conn: Connection | null = null;
    private instance: ClaustersGui | null;
    private readonly audio: ClaustersServer | null;

    /**
     * The in-page host instance this handle drives, once it has one -- `null`
     * over a socket. A host's address in a page: hand it to a second handle
     * (`new GuiHost({ gui: first.instanceOf }).attach()`) to reach the same
     * host, the way the reference client hands a second handle the port.
     */
    get instanceOf(): ClaustersGui | null {
        return this.instance;
    }
    /** Whether `boot` brought up the host instance, so `stop` ends it. */
    private ownsInstance = false;

    /**
     * The carrier this handle talks over.
     *
     * A handle opens it in `boot`/`attach` (or is handed one), so asking before
     * either says which of the two is missing rather than returning something
     * that reaches nothing.
     */
    get connection(): Connection {
        if (!this.conn) {
            throw new Error(
                "this handle has no carrier yet -- boot() a host, attach() to " +
                    "one already running, or build it with an explicit " +
                    "`connection`.",
            );
        }
        return this.conn;
    }
    /**
     * The one widget-id namespace for this host client -- recycling, so a
     * freed subtree's ids return to the pool. Windows and widgets share it.
     */
    private alloc: GuiIdAllocator;
    /** Whether this handle takes the whole of its host's widget ids. */
    private readonly wholeShare: boolean;
    /** The window ids opened through `open` and not yet closed. */
    private readonly opened = new Set<number>();
    /**
     * The applications' windows this client holds -- opened, or taken by
     * their id -- until it closes them or lets go of them: what `stop` lets
     * go of.
     */
    private readonly apps = new Set<number>();
    /** Whether this handle's carrier was handed to it (`connection`). */
    private readonly handed: boolean;
    /** What renews the hold on {@link GuiHost.apps}, while it runs. */
    private renewing: ReturnType<typeof setInterval> | null = null;
    /**
     * id -> its child ids, for every widget this client defined -- the subtree
     * `free` walks to return the whole branch's ids to the pool.
     */
    private readonly children = new Map<number, number[]>();
    /**
     * Window id -> the handle handed out for it, so a redraw refreshes it
     * in place instead of orphaning the caller's copy.
     */
    private readonly handles = new Map<number, WindowHandle>();
    /**
     * The stamp of the last `/gui_event` seen -- what `ack` answers. The host
     * numbers every edit it emits so an owner's reply can name which one it is
     * about; zero means nothing has arrived yet.
     */
    lastSeq = 0;
    /**
     * The document version the last `/gui_event` was made against -- what the
     * host had been told when the hand let go. Zero means the host cannot say,
     * which is what an owner that never reports a version leaves it with, and
     * which an owner reads as *apply unchecked*.
     */
    lastVersion = 0;
    private readonly onEventHandlers = new Map<number, (...args: EventArgs) => void>();
    /**
     * Per widget, the interface-event callbacks by tag (`onPress`, `onRelease`,
     * `onClick`). Kept apart from {@link onEventHandlers} because they are a
     * different vocabulary, not a filter over the same one, and because both
     * may be registered on one widget at once.
     */
    private readonly onInterfaceHandlers = new Map<number, Map<string, () => void>>();
    private readonly onClosedHandlers = new Map<number, () => void>();
    private quitHooks: {
        quit: () => void;
        save: ((document: OwnDocument) => boolean | Promise<boolean>) | null;
        unsaved: ((documents: UnsavedDocument[]) => void) | null;
        left: ((kept: unknown[]) => void) | null;
    } | null = null;
    /** What an application left each closed window as (`/gui_closed`'s second argument), until its handler takes it. */
    private readonly left = new Map<number, unknown>();
    /** The session each window let go of (`/gui_closed`'s third argument), until its handler takes it. */
    private readonly leftSnapshot = new Map<number, unknown>();
    /**
     * What is waiting for a window to go away -- see {@link GuiHost.waitWhile}.
     * A set of checks rather than one promise, because several callers may be
     * waiting on different windows of the same host.
     */
    private readonly waiters = new Set<() => void>();
    /** This host's application clock, built by {@link GuiHost.clock}. */
    private appClock: AppClock | null = null;
    private readonly handlers = new Set<(msg: OscMessage) => void>();
    private readonly pending = new Set<Pending>();
    /** The seq the next application call is answered by. */
    private appSeq = 0;
    private readonly listener: (packet: Uint8Array) => void;
    /**
     * The page surface this host draws on, when it is an in-page one -- where a
     * def's canvas comes from. `null` for a host reached over a socket, which
     * has windows of its own and no document to mount into.
     */
    page: ClaustersGui | null = null;
    /** Window id -> the disposer that stops following its element's box. */
    private readonly fitted = new Map<number, () => void>();
    /**
     * The canvases this host made for a window -- in an element, or of its
     * own -- which go when the window does, as a native window leaves the
     * screen. A canvas the page handed over is the page's and stays.
     */
    private readonly made = new Map<number, HTMLCanvasElement>();
    /**
     * Widget id -> the sources that widget draws, so a recycled widget stops
     * being one of the live ends a `Source.set` reaches.
     */
    private readonly sources = new Map<number, Source[]>();
    /** The parameters this host has of this client, by id. */
    private readonly params = new Map<number, Param>();
    /** The reports of parameters held until the turn ends ({@link GuiHost.dispatch}). */
    private readonly waiting: OscMessage[] = [];
    private turn: ReturnType<typeof setTimeout> | undefined;

    /**
     * A handle on a GUI host. **Reaches nothing**: it builds the widget-id
     * allocator and sends no packet, exactly as the reference client's
     * `GuiHost(...)` does.
     *
     * `transport` names where the host is, the way the reference names it with
     * a transport and an address, and the handle opens the carrier itself when
     * a verb needs it:
     *
     * - `"page"` (the default) -- the `clausters-gui` wasm host in this tab.
     * - `"ws"` -- a native `clausters-gui --ws` host at `url`.
     *
     * Then one of the two verbs, and as with the audio `Server` **they are what
     * say who owns what**: {@link GuiHost.boot} brings up a host this handle
     * owns, {@link GuiHost.attach} connects to one already running and owns
     * nothing.
     *
     * `share` takes one slice of the widget-id space instead of all of it,
     * for a host with more than one client naming widgets on it -- the same
     * arrangement, and the same arithmetic, as the audio `Server`'s (see
     * `IdShare`).
     */
    constructor({
        transport = "page",
        url = DEFAULT_WS_URL,
        gui,
        engine,
        connection,
        share,
    }: GuiHostOptions = {}) {
        this.carrierKind = transport;
        this.carrierUrl = url;
        this.instance = gui ?? null;
        this.audio = engine ?? null;
        this.alloc = new GuiIdAllocator(undefined, undefined, share);
        this.wholeShare = share === undefined || share.of === 1;
        this.listener = (packet) => this.dispatch(packet);
        this.handed = connection !== undefined;
        if (connection) this.openOn(connection);
    }

    /**
     * **`window` is this client's** until it closes it or lets go of it, and
     * the hold on it is renewed meanwhile, where the host has to be told.
     */
    private hold(window: number): void {
        this.apps.add(window);
        if (this.renewing !== null || !this.renews()) return;
        this.renewing = setInterval(() => this.renew(), RENEW_EVERY * 1000);
        // a timer of its own keeps no program alive
        (this.renewing as { unref?: () => void }).unref?.();
    }

    /**
     * Whether the host has to be told this client still holds its windows:
     * the page's own host and a WebSocket's end are heard going, so only a
     * carrier handed to the handle may need it -- one on UDP, whose host
     * holds its windows for a time and no longer.
     */
    private renews(): boolean {
        return this.handed && !(this.conn instanceof OscWsInterface);
    }

    /**
     * **`/gui_app_renew` while this client holds an application's window**:
     * the host lets go of the windows of a client on UDP that stopped
     * renewing, as it does of a connection's that closed. Ends when nothing
     * is held or the handle stops.
     */
    private renew(): void {
        if (this.apps.size === 0 || !this.conn) {
            this.stopRenewing();
            return;
        }
        try {
            this.send("/gui_app_renew");
        } catch (error) {
            log.debug("renewing: %s", error);
        }
    }

    private stopRenewing(): void {
        if (this.renewing !== null) clearInterval(this.renewing);
        this.renewing = null;
    }

    /** Wires this handle's reply listener onto a carrier, once it exists. */
    private openOn(connection: Connection): void {
        this.conn = connection;
        connection.addReply(this.listener);
    }

    /**
     * Opens this handle's carrier, or returns the one it already has.
     *
     * `own` is the difference between the two verbs and is the whole of it: a
     * boot gets a host instance of its own, an attach the one already running
     * in this page. A socket is neither -- it points at a `clausters-gui`
     * process this page did not start and cannot, so `boot` refuses it first.
     */
    private async openCarrier(own: boolean): Promise<Connection> {
        if (this.conn) return this.conn;
        await loadCore();
        if (this.carrierKind === "ws") {
            this.openOn(await OscWsInterface.open(this.carrierUrl));
            return this.conn!;
        }
        const linked = this.instance ? null : workerGuiLink();
        if (linked !== null) {
            // A worker's page host, over the link its starter left.
            this.openOn(await portConnection(linked));
            return this.conn!;
        }
        const found = this.instance
            ?? (own
                ? newGuiHost(this.audio ? { engine: this.audio } : {})
                : pageGuiIfUp());
        if (!found) {
            throw new Error(
                "no GUI host is running in this page -- attach() is for a host " +
                    "already up, and nothing has booted one here. boot() one " +
                    "instead, which brings up its own.",
            );
        }
        this.ownsInstance = own && !this.instance;
        // **The page's own host is one widget namespace**, and components are
        // mounted on it from the page's table: a handle attached to it names
        // its widgets from that same table, so neither is handed the other's
        // ids. A host of this handle's own, or a share of one, keeps its own.
        if (!own && !this.instance && this.wholeShare && this.alloc.inUse === 0) {
            this.alloc = GuiIdAllocator.page();
        }
        this.instance = await found;
        this.openOn(await pageGuiConnection(this.instance));
        return this.conn!;
    }

    // ---- coming up, and going down ----

    /**
     * Bring up the host this handle points at, and return `this`.
     *
     * The page's own host, in other words: this carrier goes to the wasm host
     * in this document, so booting is having it -- and what the verb *adds* is
     * the surface it draws on, the canvases a view opened here gets. Over a
     * socket there is nothing to bring up (a tab starts no process on another
     * machine), and this refuses with `attach` named, exactly as the audio
     * `Server` does.
     *
     * The reference client's `GuiHost.boot`, which starts a `clausters-gui`
     * process and connects to it. Pair it with {@link GuiHost.stop}, which lets
     * this client go -- and, there, stops a process it started.
     *
     * **A host alone still needs the core.** Widget ids come out of the core's
     * registry, so a page that boots a host and no server awaits
     * {@link loadCore} first; one that opened a `Server` or went through
     * `Session` already has it. The reference client has no such line -- its
     * core is in the process.
     *
     * **`dock`** opens every window as a pane of one surface, side by
     * side, instead of a canvas each -- the reference client's
     * `boot(dock=True)`. A native host opens a window of its own for
     * it; a page's draws into the canvas of the element named here, which
     * it follows as {@link ClaustersGui.fit} makes a window's canvas follow.
     *
     * **`project`** is the project the host is in, a {@link Project} or its
     * folder in the page's storage. A page is in none until it says one, so
     * with none given the host is in none.
     */
    async boot({
        adoptAmbient = true,
        dock,
        project,
    }: { adoptAmbient?: boolean; dock?: Element; project?: Project | string | false } = {}): Promise<this> {
        if (this.carrierKind === "page" && !this.conn && !this.instance && workerGuiLink() !== null) {
            throw new Error(
                "this worker's GUI host is the one of the page that started it, which is " +
                    "already running -- attach() to it (or session.gui()), which a worker can.",
            );
        }
        if (this.carrierKind === "ws" && !this.conn) {
            throw new Error(
                `this handle points at ${this.carrierUrl} and a page can start ` +
                    "nothing there -- attach() to the host running at that " +
                    "address, or boot() one with the default transport, which " +
                    "brings up a host in this tab.",
            );
        }
        const connection = await this.openCarrier(true);
        const page = (connection as Partial<PageGuiConnection>).gui;
        if (page === undefined) {
            throw new Error(
                "this carrier goes to a host over a socket and a page can start " +
                    "nothing there -- attach() to the host running at that address.",
            );
        }
        this.page = page;
        if (dock !== undefined) page.dock(dock);
        if (project) await this.openProject(project);
        if (adoptAmbient) this.adoptAmbient();
        return this;
    }

    /**
     * Connect this handle to a host **already running**, and return `this`.
     *
     * The other half of `boot`, for the host nobody here started: a
     * `clausters-gui --ws` on this machine or another. Ownership is the
     * difference and it runs through the pair -- this handle did not start that
     * host, so `stop` lets the client go and leaves the host standing, windows
     * and all.
     *
     * Unlike a bare `new GuiHost(...)`, this **verifies**: a socket that
     * connects proves a listener, not a host, so a carrier with nothing behind
     * it throws here rather than sending every later `/gui_def` into a void
     * that reports nothing back. The probe is a `/gui_query` for an id nobody
     * defined -- a host that is up answers it (with an empty type), and one
     * that is not answers nothing.
     */
    async attach({
        timeout = 1.0,
        adoptAmbient = true,
    }: { timeout?: number; adoptAmbient?: boolean } = {}): Promise<this> {
        await this.openCarrier(false);
        try {
            await this.query(PROBE_ID, timeout);
        } catch (error) {
            if (!(error instanceof ReplyTimeout)) throw error;
            throw new Error(
                `no GUI host answers on ${this.connection.url ?? "this carrier"} -- ` +
                    `nothing replied to /gui_query within ${timeout}s. Start one ` +
                    "(`clausters-gui --ws`), or point this handle where one is running.",
            );
        }
        // A second handle on the page's host is still drawing in this
        // document, so it needs the surface as much as the first: what `boot`
        // marks and this does not is *ownership*, never what the host is.
        const page = (this.connection as Partial<PageGuiConnection>).gui;
        if (page !== undefined) this.page = page;
        if (adoptAmbient) this.adoptAmbient();
        return this;
    }

    /**
     * Register as the **ambient** host when none is, first-wins -- so
     * `view(...).open()`, `plot` and `scope` land here instead of opening a
     * second host. The mirror of the audio `Server`'s default-session
     * adoption, and `stop` gives the registration up.
     */
    adoptAmbient(): this {
        if (ambientHost() === null) setAmbientHost(this);
        return this;
    }

    // ---- windows: open / close (the tree is a `window`-rooted GuiDef) ----

    /**
     * This host client's widget-id namespace ({@link GuiIdAllocator}).
     *
     * Exposed because a namespace is a **client-side resource**, not a verb of
     * the protocol: a view names its widgets in the host's table so that two
     * views on one host cannot pick the same number, and it reaches the table
     * rather than asking the host to forward every call.
     */
    get ids(): GuiIdAllocator {
        return this.alloc;
    }

    /**
     * A fresh id, unique across everything this host client names -- windows
     * and widgets share one recycling namespace, so a widget id never repeats
     * across windows. A freed subtree's ids return to the pool.
     */
    allocId(): number {
        return this.alloc.alloc();
    }

    /**
     * Opens a window from a `window`-rooted GuiDef and returns its handle.
     *
     * A thin, id-managing wrapper over `define`: without an `id` one is
     * assigned (and remembered, so `close`/`closeAll` free it); pass one to
     * name the root yourself. Id-less **widgets** inside `tree` are assigned
     * too, in place -- see `define`. Any `blobs` ride along as they do there.
     */
    open(
        tree: GuiNode,
        {
            id,
            blobs = [],
            element,
        }: { id?: number; blobs?: readonly Uint8Array[]; element?: Stage | null } = {},
    ): WindowHandle {
        const wid = id ?? this.allocId();
        // The wire opens an OS window for a `window`-rooted def and nothing
        // else, so a root that is not one is framed here: any node opens, and
        // the frame hugs whatever it holds rather than padding it out.
        const root = tree.type === "window" ? tree : view({ hug: true }, tree);
        if (element != null && this.page === null) {
            throw new Error(
                "this host has windows of its own, not a document to mount " +
                    "into -- an element is only meaningful for a host on this page",
            );
        }
        let canvas: HTMLCanvasElement | undefined;
        // a pane of the dock draws in the dock's canvas
        if (this.page !== null && !this.page.docked) {
            // A page has no window manager, so *a view with no parent is a
            // window* finishes here: with an element, the view takes that
            // element's box; with none, it gets a canvas of its own. Either
            // way it is this view's canvas and not a page-wide one, which is
            // what lets a document hold as many as it opens.
            canvas = element != null ? canvasIn(element) : newCanvas();
            if (!(element instanceof HTMLCanvasElement)) this.made.set(wid, canvas);
            // Before the `/gui_def`: the carrier attaches the page's fallback
            // canvas to a def fed without one, and `attach` is idempotent, so
            // the canvas chosen here is the one the def keeps.
            this.page.attach(wid, canvas);
        }
        const handle = this.define(wid, root, blobs);
        handle.canvas = canvas ?? null;
        this.opened.add(wid);
        if (canvas !== undefined && element != null && this.page !== null) {
            this.fitted.get(wid)?.();
            // The host never reads the DOM, so the page reports the box -- and
            // keeps reporting it, since an element's size and the display's
            // scale move independently.
            this.fitted.set(wid, this.page.fit(wid, element, canvas));
        }
        return handle;
    }

    /**
     * `/gui_def <id> <json> [blob...]` -- build a whole widget tree in one
     * message, returning its `WindowHandle`. Trailing `blobs` (e.g. waveform
     * samples from `samplesToBlob`) ride alongside the JSON and are
     * referenced by index from a widget's `blob` property.
     *
     * Widgets built **without an id** get a fresh host-unique one here,
     * written into the caller's object **in place** -- so after
     * `define`/`open` the widget you kept a reference to reads back as
     * `widget.id`, ready for `set`/`bind`. Ids you picked are kept verbatim;
     * they share one recycling namespace across every window on this host
     * (allocation starts at 1000, so hand-picked ids below 1000 never collide
     * with assigned ones). Any widget given a `name` is bound in the returned
     * handle. Re-defining an existing id **redefines** it (the old subtree's
     * ids return to the pool first, mirroring the host freeing it).
     */
    define(id: number, tree: GuiNode, blobs: readonly Uint8Array[] = []): WindowHandle {
        const previous = this.handles.get(id);
        const inherited = new Map<string, (...args: EventArgs) => void>();
        const inheritedHand = new Map<string, Map<string, () => void>>();
        const rootHandler = this.onEventHandlers.get(id);
        const rootHand = this.onInterfaceHandlers.get(id);
        if (this.children.has(id)) {
            if (previous !== undefined) {
                for (const name of previous.names()) {
                    const wid = previous.widget(name).id;
                    const func = this.onEventHandlers.get(wid);
                    if (func !== undefined) inherited.set(name, func);
                    // The interface handlers travel by name for the same
                    // reason: `onClick` is a callback of the widget the name
                    // points at, and a redrawn window that dropped them would
                    // look like a button that stopped working.
                    const hand = this.onInterfaceHandlers.get(wid);
                    if (hand !== undefined) inheritedHand.set(name, hand);
                }
            }
            this.recycleSubtree(id, true);
        }
        const names = new Map<string, number>();
        const controls = new Map<number, string>();
        const extra: Uint8Array[] = [];
        const params = new Map<number, [Param | null, Record<string, unknown>]>();
        const document = this.stamp(tree, id, names, controls, extra, blobs.length, params);
        if (params.size > 0) document.params = [...params.values()].map(([, listed]) => listed);
        // A redraw takes fresh ids from the pool, so a handler kept under the
        // old id would be orphaned -- or fire for whatever widget inherited
        // that number. A callback belongs to the widget the *name* points at.
        if (rootHandler !== undefined) this.onEventHandlers.set(id, rootHandler);
        if (rootHand !== undefined) this.onInterfaceHandlers.set(id, rootHand);
        for (const [name, func] of inherited) {
            const wid = names.get(name);
            if (wid !== undefined) this.onEventHandlers.set(wid, func);
        }
        for (const [name, hand] of inheritedHand) {
            const wid = names.get(name);
            if (wid !== undefined) this.onInterfaceHandlers.set(wid, hand);
        }
        this.send("/gui_def", ["i", id], toJson(document), ...blobs, ...extra);
        for (const [wid, [shared]] of params) shared?.declaredOn(this, wid);
        if (previous !== undefined) {
            previous.refreshNames(names, controls);
            return previous;
        }
        const handle = new WindowHandle(this, id, names, controls);
        this.handles.set(id, handle);
        return handle;
    }

    /**
     * `/gui_def <id> <json>` on a widget **inside** an open window: build that
     * subtree again and leave the rest of the window exactly as it is.
     *
     * {@link GuiHost.define} redefines a widget too -- the host frees the old
     * subtree either way -- but it is written for a **window**: it replaces the
     * handle's whole name map with the names of the tree it was handed, which
     * for a subtree would leave the window resolving only that subtree's names.
     * So this is the same message with the bookkeeping a part needs: the names
     * under the old subtree go, the new ones join what the window already had,
     * and the handle a page is holding stays the one it holds.
     *
     * Why it exists at all: a widget that appeared or went can only arrive by a
     * definition, and doing that to the **window** rebuilds every widget in it --
     * so a clip dropped on one track took the zoom, the scroll and the selection
     * of every other track with it. `/gui_def` names any widget, so the answer is
     * to name the smallest one that changed.
     */
    redefine(
        id: number,
        tree: GuiNode,
        blobs: readonly Uint8Array[] = [],
        window?: number,
    ): void {
        const held = window === undefined ? undefined : this.handles.get(window);
        const gone = this.subtreeIds(id);
        const inherited = new Map<string, (...args: EventArgs) => void>();
        const inheritedHand = new Map<string, Map<string, () => void>>();
        for (const name of held?.names() ?? []) {
            const wid = held?.widget(name).id;
            if (wid === undefined || !gone.has(wid)) continue;
            const func = this.onEventHandlers.get(wid);
            if (func !== undefined) inherited.set(name, func);
            const hand = this.onInterfaceHandlers.get(wid);
            if (hand !== undefined) inheritedHand.set(name, hand);
        }
        const rootHandler = this.onEventHandlers.get(id);
        const rootHand = this.onInterfaceHandlers.get(id);
        this.recycleSubtree(id, true);
        const names = new Map<string, number>();
        const controls = new Map<number, string>();
        const extra: Uint8Array[] = [];
        const params = new Map<number, [Param | null, Record<string, unknown>]>();
        const document = this.stamp(tree, id, names, controls, extra, blobs.length, params);
        if (params.size > 0) document.params = [...params.values()].map(([, listed]) => listed);
        if (rootHandler !== undefined) this.onEventHandlers.set(id, rootHandler);
        if (rootHand !== undefined) this.onInterfaceHandlers.set(id, rootHand);
        for (const [name, func] of inherited) {
            const wid = names.get(name);
            if (wid !== undefined) this.onEventHandlers.set(wid, func);
        }
        for (const [name, hand] of inheritedHand) {
            const wid = names.get(name);
            if (wid !== undefined) this.onInterfaceHandlers.set(wid, hand);
        }
        this.send("/gui_def", ["i", id], toJson(document), ...blobs, ...extra);
        for (const [wid, [shared]] of params) shared?.declaredOn(this, wid);
        held?.mergeNames(gone, names, controls);
    }

    /**
     * Every widget id under `id`, itself included -- what a redefine is about to
     * replace, read before it is replaced.
     */
    private subtreeIds(id: number): Set<number> {
        const found = new Set<number>([id]);
        for (const child of this.children.get(id) ?? []) {
            for (const held of this.subtreeIds(child)) found.add(held);
        }
        return found;
    }

    /**
     * Instantiates a **persisted** GuiDef by name (`/gui_load`) -- the host
     * replays it as its saved `/gui_def`. The tree is the host's, so this
     * client neither allocates its ids nor resolves its names.
     */
    load(name: string): void {
        this.send("/gui_load", name);
    }

    /**
     * `/gui_font <blob> [family]` -- draw text with this typeface from now on.
     *
     * `face` is a raw TrueType/OpenType file (the host's rasterizer does not
     * decompress WOFF2, so a Google Fonts CSS URL is not one), served with CORS
     * if it comes from another origin -- a CSS `@font-face` cannot serve here,
     * since the host draws into a canvas and never reads the document's fonts.
     * A face is a property of the **host**, not of a window, so the call
     * carries no id and every window it has open -- and every one it opens
     * later -- draws with it.
     *
     * Loading one **relayouts nothing**: the size table never followed the
     * typeface, so the same tree comes up the same size before and after and a
     * face may be handed over at any point. What changes is that `textSize`
     * becomes continuous rather than quantized to half-steps of the cell, which
     * a bitmap glyph's own pixels require.
     *
     * Until then the host draws with the faces it carries, a subset of DejaVu
     * Sans and one of Noto Sans Devanagari under it, the same in a page and in
     * a native window. The handed face replaces the first. Bytes it cannot
     * read are logged and leave it on the face it had, and so does a host
     * built without a rasterizer, which draws with its embedded bitmap face.
     * Neither is an error here.
     *
     * With a `family` the face draws that family instead of the interface:
     * `"mono"` is code's face and `"mono_bold"` its bold weight, which the
     * host otherwise draws in the JetBrains Mono it carries. An empty `face`
     * gives that family the host's own face back.
     */
    font(face: Uint8Array, family?: "mono" | "mono_bold"): void {
        if (family === undefined) {
            this.send("/gui_font", face);
        } else {
            this.send("/gui_font", face, family);
        }
    }

    /**
     * `/gui_theme <json>` -- draw the chrome from these colors from now on.
     *
     * A partial `{"role": "#rrggbb[aa]"}` table: the same one a container's
     * `theme` prop takes, scoped to the **host** rather than to a subtree. It
     * carries no id for that reason -- a look is a property of the host, exactly
     * as a typeface is -- and it is the base every theme group is resolved over,
     * so handing one over re-resolves the groups in every open window and
     * redraws them. A group overlays what it *inherits*, so moving the base
     * moves what a group means.
     *
     * The reserved `"look"` key picks one of the host's two looks, `"dark"`
     * (the default) or `"light"`, under every role laid:
     * `theme({ look: "light" })` is the light look with the colors the host was
     * given before.
     *
     * A value that is itself a table is **an application's**, and holds in the
     * windows that name it in their `keys`:
     * `theme({ editor: { look: "light" }, audio: { trace: "#4cc7f2" } })`.
     * `null` gives a role, or an application's table, up: it goes back to what
     * the look says. The tables named `dark` and `light` hold the colors of
     * that look alone. A whole theme, in place of the one in force, is
     * {@link GuiHost.layTheme}.
     *
     * Unknown roles and unreadable colors are logged by the host and skipped;
     * nothing here is refused. The native launch-time spelling is `--theme
     * <file.toml>`, which a page has no counterpart for -- this verb is how a
     * tab does it, and how a script does it after launch.
     */
    theme(table: StyleTable<string>): void {
        this.send("/gui_theme", JSON.stringify(table));
    }

    /**
     * `/gui_metrics <json>` -- lay out with these sizes from now on.
     *
     * {@link GuiHost.theme}'s counterpart for lengths: a partial
     * `{"role": number}` table over the metrics every widget reads its
     * paddings, strips and hit slop from. The reserved `scale` key generates
     * the whole set at a density, under every role laid. An application's own
     * sizes go in a table under its name and `null` gives one up, as in
     * {@link GuiHost.theme}.
     *
     * Every canvas re-resolves the roles at its own scale and redraws.
     */
    metrics(table: StyleTable<number>): void {
        this.send("/gui_metrics", JSON.stringify(table));
    }

    /**
     * `/gui_style`: **the tables in force**, whole, as the host draws from
     * them, so a GuiDef may be built from a theme's own values.
     *
     * `scope` reads an application's, by the name its windows give in their
     * `keys`: `await host.style("multitrack")`.
     */
    async style(scope: string | null = null, timeout = 5): Promise<HostStyle> {
        return (await this.app("/gui_style", [JSON.stringify({ scope })], timeout)) as HostStyle;
    }

    /**
     * `/gui_style`: **put a whole theme in force**, in place of the one that
     * was, in every window or in `scope`'s alone; resolves to the tables in
     * force after it ({@link GuiHost.style}), with a line in `warnings` for
     * each role or color the host could not read, which it skipped.
     *
     * `theme` is a {@link Theme}, its table, or the name of one the user keeps;
     * `null` goes back to the one the user chose. What {@link GuiHost.theme} and
     * {@link GuiHost.metrics} laid stay over it. It holds for as long as the
     * host runs: what a user chooses in the Theme menu is kept, and this is
     * not.
     *
     * Rejects for a name there is no theme by, or a table that is no theme.
     */
    async layTheme(
        theme: Theme | ThemeData | string | null,
        scope: string | null = null,
        timeout = 5,
    ): Promise<HostStyle> {
        const lay = theme instanceof Theme ? theme.data() : theme;
        const request = JSON.stringify({ lay, scope });
        return (await this.app("/gui_style", [request], timeout)) as HostStyle;
    }

    /**
     * `/gui_keys <json>` -- perform these verbs on these keys from now on.
     *
     * A partial `{"verb": "chord"}` table, a value being one chord
     * (`"Ctrl+Shift+Z"`, `"Space"`, `"F1"`) or a list of them, and `[]`
     * unbinding the verb. It overlays the host's key table, and a chord means
     * one verb: binding it here takes it from whatever had it. `Ctrl` is the
     * platform's command key -- Command on a Mac, where `Cmd` spells it too.
     *
     * A verb the host performs (`split`, `copy`, `play`, ...) moves to the new
     * key. **Any other name is the application's**: pressing its chord reports
     * `<verb>` from the window, or -- when the window's menu bar has an entry
     * for that verb -- exactly the `"menu" <verb>` its pick reports, so a
     * window with no chrome at all still has commands. A menu shows the chord
     * beside every entry whose verb is bound.
     *
     * Chords that cannot be read are logged by the host and skipped. The native
     * launch-time spelling is `--keys <file.toml>` (`[gui.keys]` in the shared
     * config), which a page has no counterpart for -- this verb is how a tab
     * sets them.
     */
    keys(table: Record<string, string | string[]>): void {
        this.send("/gui_keys", JSON.stringify(table));
    }

    /**
     * `/gui_motion <0|1>` -- whether what opens over a window comes in.
     *
     * On (the default), a list, a tip, a hover card and a dialog fade in and
     * grow from 95 % of their size over a tenth of a second, a list or a tip
     * sliding the last few pixels from the side it opens off; off, each
     * appears at once. Nothing is drawn for it once each stands, and a
     * capture always shows them standing.
     *
     * It is the host's, for every canvas. The native launch-time spelling is
     * `--no-motion` (`motion = false` under `[gui]` in the shared config),
     * which a page has no counterpart for -- this verb is how a tab says it.
     */
    motion(on: boolean): void {
        this.send("/gui_motion", ["i", on ? 1 : 0]);
    }

    /**
     * `/gui_verb <id> <verb>` -- perform `verb` on window `id` (an id or a
     * handle) as its key, its menu entry or its tool would, and resolve once
     * it is done.
     *
     * The window's verbs are an API, and this is its door: the verb is offered
     * to the focused element, the window's `main` view and the window, and one
     * none of them performs goes to the window's owner as the window would
     * tell it. What it edits reaches the owner as the same `/gui_event` a
     * gesture sends. An editor calls it as `editor.verb(name)`.
     *
     * **It resolves once the host answers `/gui_performed`**: on a window an
     * application holds, once the application has answered the verb and the
     * work it started (a render) has landed, so the next line of a script
     * finds it done; on a window a client owns, once the host has performed
     * it, the events it sent delivered. `timeout`, in seconds, bounds the
     * wait, which has no limit by default (`null`), since a render takes as
     * long as the take is.
     *
     * Rejects with a `RangeError` carrying the reason when the window refused
     * the verb -- not available now, a name it has no verb for, its owner's
     * own reason -- which is what its status bar says; with a `ReplyTimeout`
     * past `timeout`.
     */
    async verb(id: number | { id: number }, verb: string, timeout: number | null = null): Promise<void> {
        const target = typeof id === "number" ? id : id.id;
        const reply = this.awaitReply(
            (msg) => msg.addr === "/gui_performed" && Number(msg.args[0]) === target,
            timeout,
            `/gui_performed for window ${target}`,
        );
        this.send("/gui_verb", ["i", target], verb);
        const args = (await reply).args;
        if (args.length > 2) throw new RangeError(String(args[2]));
    }

    /**
     * The ids of the windows this client opened and has not seen closed, in
     * ascending order -- what a script that looks at every open window
     * ({@link GuiHost.capture}) walks.
     */
    get windows(): number[] {
        return [...this.opened].sort((a, b) => a - b);
    }

    /**
     * `/gui_pointer <id> <kind> <x> <y> [mods]` -- a hand played to window
     * `id` (an id or a handle): a `"press"`, a `"move"` or a `"release"` of the
     * primary button at `(x, y)`, or a `"context"`, the secondary button's
     * press, which opens the context menu of what is there.
     *
     * The host hands it to the window's gesture machine as its own pointer
     * input does, so a scripted drag *is* the drag: a move drags while the
     * button is down and hovers otherwise, and what it edits reaches the owner
     * as the gesture's `/gui_event`. The point is in the window's device
     * pixels, which are a capture's ({@link GuiHost.capture}): what is found in
     * the picture is pointed at there. `mods` names the modifiers held for that
     * one event, `+`-separated (`"shift"`, `"ctrl+alt"`); `ctrl` is the command
     * key, as in a key table.
     */
    pointer(
        id: number | { id: number },
        kind: "press" | "move" | "release" | "context",
        x: number,
        y: number,
        mods = "",
    ): void {
        const target = typeof id === "number" ? id : id.id;
        const args: MsgArg[] = [["i", target], kind, ["f", x], ["f", y]];
        if (mods) args.push(mods);
        this.send("/gui_pointer", ...args);
    }

    /**
     * `/gui_keypress <id> <key> [mods]`: a key pressed on window `id` (an id
     * or a handle), with `mods` held for that one press.
     *
     * The host hands it to the window's one keyboard dispatch as its own
     * keyboard does: an open list, the focus ring, the focused element, then
     * the key table and the verb it names. `key` is spelled as a key table
     * spells it, one character (`"a"`, `"?"`) or a named key (`"space"`,
     * `"Enter"`, `"Backspace"`, `"Delete"`, `"Left"`, `"Home"`, `"Escape"`,
     * `"Tab"`, `"F5"`), and `mods` as {@link GuiHost.pointer}'s (`"shift"`,
     * `"ctrl+alt"`). A letter is what the keyboard would give: upper case
     * under Shift alone, lower case under Ctrl or Alt. What it edits reaches
     * the owner as the key's `/gui_event`.
     */
    pressKey(id: number | { id: number }, key: string, mods = ""): void {
        const target = typeof id === "number" ? id : id.id;
        const args: MsgArg[] = [["i", target], String(key)];
        if (mods) args.push(mods);
        this.send("/gui_keypress", ...args);
    }

    /**
     * `/gui_text <id> <text>`: `text` typed into window `id` (an id or a
     * handle): each character pressed in turn with no modifier held, as the
     * window types what an input method committed. A newline is Enter and a
     * tab is Tab; a text holding any other control character is refused whole
     * by the host.
     */
    typeText(id: number | { id: number }, text: string): void {
        const target = typeof id === "number" ? id : id.id;
        this.send("/gui_text", ["i", target], String(text));
    }

    /**
     * `/gui_capture <id> <path>` -- write the picture of window `id` (an id or
     * a handle) to `path` as a PNG, and resolve to the path once the file is
     * whole.
     *
     * The picture is the screen's: the host draws the window's frame with the
     * same render the window is drawn with, into a texture of the window's
     * size, and reads it back. Live views -- a meter, a playhead -- are where
     * they are at the moment the host handles it. A path means what it means
     * to every verb that takes one: in a page, a path in the page's own
     * storage; against a native host, one of its disk, a relative one being
     * this program's when the host is on this machine. Answers the path
     * written.
     *
     * **It waits for the turns before it.** A verb or a gesture that edits
     * goes to the window's owner, and the owner's corrections come back as
     * `/gui_set`s; a picture asked for at once could show the window before
     * they arrived. So this first asks the host a question and waits for the
     * answer, which comes after every event the host sent before it -- by then
     * the owner has applied them all and sent what they answered -- and only
     * then asks for the picture.
     *
     * Rejects with `CaptureError` when the host says it wrote nothing, and with
     * `ReplyTimeout` when it does not answer within `timeout` seconds.
     */
    async capture(id: number | { id: number }, path: string, timeout = 5.0): Promise<string> {
        const window = typeof id === "number" ? id : id.id;
        path = sentPath(path, this.connection);
        await this.query(window, timeout);
        const reply = this.awaitReply(
            (msg) =>
                msg.addr === "/gui_captured" &&
                Number(msg.args[0]) === window &&
                String(msg.args[1]) === path,
            timeout,
            `/gui_captured for window ${window}`,
        );
        this.send("/gui_capture", ["i", window], path);
        const args = (await reply).args;
        if (args.length > 2) {
            throw new CaptureError(`window ${window}: ${path}: ${String(args[2])}`);
        }
        return path;
    }

    /**
     * `/gui_activity <window>` -- **what window `id` costs**, and why.
     *
     * What the host did for the window since it opened: `ticks` (frame ticks
     * that reached it), `whole`, `live`, `scroll`, `parts` and `still`
     * (frames that drew the whole picture, only the live layers, the picture
     * moved with a view that follows the cursor, the parts of it that
     * changed, or found nothing to draw) with `whole_us`, `live_us`,
     * `scroll_us` and `parts_us` (their time, in microseconds),
     * `clock_queries`,
     * `transport_queries`, `read_backs` and `tree_queries` (the questions a
     * tick sent the server for it), `fetches` and `fetched_bytes` (what
     * downloads brought it), `streamed` (the buses and taps the page
     * subscribes for it now), and what the drawn frames cost by phase in
     * microseconds -- `layout_us` (placing the tree), `build_us` (drawing it
     * into meshes), `upload_us` (writing them to the card), `encode_us`
     * (recording the pass) and `present_us` (taking a drawable and presenting
     * it) -- with `uploaded_bytes` and `placed` (widgets laid out). With them, `visible` (whether it can be seen)
     * and `demand`: the reasons it is ticking now -- `"animated"`, `"fed"`,
     * `"playhead"`, `"recording"`, `"fetching"`, `"timer"`, `"edge_scroll"`,
     * `"read_back"`, `"node_tree"`, `"midi"` -- empty for a window with no
     * recurring work. Two readings apart in time give what the window did in
     * between.
     *
     * An empty object means the host has no such window. Rejects with
     * `ReplyTimeout` when the host does not answer.
     */
    async activity(id: number | { id: number }, timeout = 1.0): Promise<WindowActivity> {
        const window = typeof id === "number" ? id : id.id;
        const reply = this.awaitReply(
            (msg) => msg.addr === "/gui_activity.reply" && Number(msg.args[0]) === window,
            timeout,
            `/gui_activity.reply for window ${window}`,
        );
        this.send("/gui_activity", ["i", window]);
        return activityOf((await reply).args.slice(1));
    }

    /**
     * **What window `id` costs over the next `seconds`**: two
     * {@link GuiHost.activity} readings that far apart, and what moved between
     * them.
     *
     * The host's counterpart of `Server.profile`: start what should be
     * measured, call this, and read where the window's time went -- its
     * ticks, its frames by kind and each frame phase in microseconds, the
     * bytes it uploaded and the queries and downloads it asked for. Every
     * counter is the difference over the window, and `seconds` the window as
     * this client measured it; `visible` and `demand` are as they stand at its
     * end. `formatWindowProfile` reads it out.
     *
     * An empty object means the host has no such window.
     *
     * @param id - the window.
     * @param seconds - how long to measure.
     * @param timeout - how long to wait for each reading, in seconds.
     */
    async profile(id: number | { id: number }, seconds = 5.0, timeout = 1.0): Promise<WindowProfile> {
        const first = await this.activity(id, timeout);
        if (Object.keys(first).length === 0) return {};
        const started = performance.now();
        await new Promise((resolve) => setTimeout(resolve, seconds * 1000));
        const second = await this.activity(id, timeout);
        if (Object.keys(second).length === 0) return {};
        return profileOf(first, second, (performance.now() - started) / 1000);
    }

    /**
     * `/gui_headClock <id> <which> [transport]` -- which counter the playheads
     * of `id` are drawn from: a window, or a widget and every view under it
     * that names none of its own. `id` is an id or a handle.
     *
     * `"device"` is the engine's sample clock, which never stops: what a host
     * watching a live server wants, since its meters, scopes and taps are all
     * on that axis. `"transport"` is a **transport's position** -- transport
     * `transport`, 0 unless named -- which holds while the transport is
     * stopped, jumps wherever `/transport_locate` puts it and wraps at a loop's
     * end, all inside the engine.
     *
     * That is the one an editor wants, and it changes what a script has to do:
     * drawing it needs no anchor (`playhead_at` of `0`) and no message per
     * frame, because seeking, looping and pausing become transport commands
     * rather than a line the script keeps in step.
     *
     * **Per view.** A view draws from the counter named on it or on its nearest
     * ancestor, then its window's, then the host's own default (the native
     * `--clock`) -- so one window can hold two views that play two timelines,
     * each on its own transport. A word the host does not know, or an id no
     * window holds, is logged and ignored, so the line keeps drawing what it
     * was drawing. It is `headClock` and not `clock` because a host already has
     * one -- its application clock -- and this names a counter, not a
     * scheduler.
     */
    /**
     * `/gui_engine`: **the applications' engine, as a client reaches it** --
     * the engine every application this host opens plays on.
     *
     * Answers `{ shm, share }`: the shared-memory segment the engine is
     * served at, which a session on the same machine attaches to over its
     * ring, and the share of the engine's ids a client allocates from
     * (`[index, of]`), beside the applications' own. A host on a display
     * opens the engine as it starts; a headless host opens it at this call,
     * and answers once it is open.
     *
     * Rejects with a `CommandError` when the engine could not be opened or
     * has no segment (a page's engine has none), and with `ReplyTimeout`
     * past `timeout`.
     */
    async engine(timeout = 10.0): Promise<{ shm: string; share: [number, number] }> {
        return (await this.app("/gui_engine", [], timeout)) as { shm: string; share: [number, number] };
    }

    /** `/gui_project`: **the project this host is in**, or `null`. */
    async currentProject(timeout = 5.0): Promise<Project | null> {
        return projectIn(await this.app("/gui_project", [], timeout));
    }

    /**
     * `/gui_project`: **put the running host in another project**, a
     * {@link Project} or its folder, and answer the one it is in then. What an
     * editor does, and a program that opens a project after its host started.
     *
     * The applications' windows close, since they play on the one engine and
     * its defs are the project's, and so do the documents of the client that
     * quits the application (`dockCall` `own_quit`), as an editor closes its
     * files. With unsaved work in them the host asks, as a quit does, and this answers once a hand has: the project the host was
     * in, when it was cancelled. `timeout` bounds that wait, which has no
     * limit by default.
     *
     * Rejects with a `RangeError` for a folder that is no project, and with
     * `CommandError` while the host is asking already or when another
     * program has the project open: a project is open in one program at a
     * time, and that one is brought to the front.
     */
    async openProject(
        project: Project | string,
        timeout: number | null = null,
    ): Promise<Project | null> {
        // the page's own host reads no storage on this thread, so the folder is
        // read here; a host over a socket reads it on its own machine
        const there = typeof project !== "string" ? project
            : this.page !== null ? await _projectAt(project)
            : new Project(sentPath(project, this.connection));
        return projectIn(await this.app("/gui_project", [there.root], timeout));
    }

    /**
     * `/gui_project`: **take the running host out of its project**, into none,
     * by {@link GuiHost.openProject}'s rule. Answers the project it is in
     * then: `null`, or the same one when a hand cancelled.
     */
    async closeProject(timeout: number | null = null): Promise<Project | null> {
        return projectIn(await this.app("/gui_project", [""], timeout));
    }

    /**
     * `/gui_keep`: **what an owner keeps of the project this host is in**,
     * under `key`, or `null` where it keeps nothing yet.
     *
     * Each owner keeps one entry of a project under a key of its own (a
     * program's name), as JSON the host never reads: what the person had
     * open, how it was arranged. The host keeps it among the user's data,
     * by the project's folder, never in the folder. The key `"host"` is the
     * host's own: the applications' windows it opens again when it goes
     * into the project, and where each application's panels stand. Rejects
     * where the host is in no project.
     */
    async projectEntry(key: string, timeout = 5): Promise<unknown> {
        const answer = (await this.app("/gui_keep", [key], timeout)) as { entry: unknown };
        return answer.entry;
    }

    /**
     * `/gui_keep`: **keep `entry` of the project this host is in**, under
     * `key` ({@link GuiHost.projectEntry}'s rule); `null` keeps nothing
     * more. Rejects where the host is in no project.
     */
    async keepProjectEntry(key: string, entry: unknown, timeout = 5): Promise<void> {
        await this.app("/gui_keep", [key, JSON.stringify(entry ?? null)], timeout);
    }

    /**
     * `/gui_preferences`: **what the reader chose for each application**,
     * `{ application: { key: value } }`, every preference in force: the
     * audio editor's, the multitrack's, the notes editor's and the score
     * editor's, by the name each is opened with, and `engine`'s, the engine
     * all of them play on: its `output` and `input` devices by name (empty
     * for the machine's), `rate` in Hz, `period` in frames and `channels` (0
     * for the device's own), and `workers`, the threads it computes on (-1
     * for as many as suit the machine; a page has none), and `buffers` and
     * `nodes`, how many it has room for (0 for its default), which are taken
     * the next time the host starts.
     *
     * A preference is in force as it is chosen: every window of the
     * application open then changes as its View menu would change it, and
     * every window opened after starts with it. What a window's menu changes
     * stays that window's until the preference is chosen again; what a
     * document keeps goes over the preference, and what a script asks as it
     * opens one goes over both. The host keeps them in a file of the user's
     * configuration, or in a page's storage.
     */
    async preferences(timeout = 5): Promise<Record<string, Record<string, unknown>>> {
        return (await this.app("/gui_preferences", [], timeout)) as Record<
            string,
            Record<string, unknown>
        >;
    }

    /**
     * `/gui_preferences`: **choose what `chosen` names**,
     * `{ audio: { rms: false } }`, `null` giving a preference back to the
     * application's own, and keep it; resolves to every preference in force
     * after it ({@link GuiHost.preferences}).
     *
     * Whole or not at all: rejects naming an application or a key none
     * declares, or a value its preference does not take, and then nothing
     * changes.
     *
     * A change of the `engine`'s **boots it again** under what is open, and
     * resolves once it runs so: what plays stops, and the windows and a
     * session on that engine go on from where they were. Rejects saying why
     * it was not taken (the device refuses it, or something is being
     * recorded), and the engine goes on as it was.
     */
    async setPreferences(
        chosen: Record<string, Record<string, unknown>>,
        timeout = 15,
    ): Promise<Record<string, Record<string, unknown>>> {
        return (await this.app("/gui_preferences", [JSON.stringify(chosen)], timeout)) as Record<
            string,
            Record<string, unknown>
        >;
    }

    /**
     * `/gui_midi_inputs`: **the MIDI inputs there are**, by name: the devices
     * connected and, on a native host, the fixed ports the preferences name
     * (`setPreferences({ midi: { inputs: [...] } })`). A track or a roll takes
     * one by its name (`midiInput`). A page's are the browser's, which the
     * first call asks the person for: they are listed once it is given.
     *
     * Rejects with `ReplyTimeout` past `timeout`.
     */
    async midiInputs(timeout = 5.0): Promise<string[]> {
        return ((await this.app("/gui_midi_inputs", [], timeout)) ?? []) as string[];
    }

    /**
     * `/gui_midi_outputs`: **the MIDI outputs there are**, by name, as
     * {@link GuiHost.midiInputs} lists the inputs. A track, a box of notes, a
     * roll or a score plays out of one by its name (`midiOutput`).
     *
     * Rejects with `ReplyTimeout` past `timeout`.
     */
    async midiOutputs(timeout = 5.0): Promise<string[]> {
        return ((await this.app("/gui_midi_outputs", [], timeout)) ?? []) as string[];
    }

    /**
     * `/gui_app_list`: **the applications' windows this host holds**,
     * whoever opened them -- this page, another client, a menu or a hand --
     * one `{ window, app, title, held, path }` each, `held` whether a client
     * holds it and `path` the file its document is in, or `null`. One no
     * client holds is taken by its id (`openApp` with `{ window }`).
     *
     * Rejects with `ReplyTimeout` past `timeout`.
     */
    async appWindows(
        timeout = 5.0,
    ): Promise<{ window: number; app: string; title: string; held: boolean; path: string | null }[]> {
        return ((await this.app("/gui_app_list", [], timeout)) ?? []) as {
            window: number;
            app: string;
            title: string;
            held: boolean;
            path: string | null;
        }[];
    }

    /**
     * `/gui_app_release`: **let go of the application's window `id`** (an id
     * or a handle) this page holds: it goes on as the host's own, asking
     * before a close loses work, until a client takes it by its id. Answers
     * `{ left, snapshot }`, what the window would leave if it closed now,
     * which the handler's structure settles from.
     *
     * Rejects with a `RangeError` for a window that holds no application or
     * that another client holds.
     */
    async releaseApp(id: number | { id: number }, timeout = 5.0): Promise<{ left: unknown; snapshot: unknown }> {
        const window = typeof id === "number" ? id : id.id;
        const answer = ((await this.app("/gui_app_release", [["i", window]], timeout)) ?? {}) as {
            left?: unknown;
            snapshot?: unknown;
        };
        // the window is no longer this page's: its close is not told here,
        // and what it would leave is kept as a close's is, for its handler
        this.opened.delete(window);
        this.apps.delete(window);
        this.onClosedHandlers.delete(window);
        if (answer.left != null) this.left.set(window, answer.left);
        if (answer.snapshot != null) this.leftSnapshot.set(window, answer.snapshot);
        this.notifyWaiters();
        return { left: answer.left ?? null, snapshot: answer.snapshot ?? null };
    }

    /**
     * `/gui_app_open`: **open an application this host owns**, and answer
     * the window it opened in, the handle {@link GuiHost.callApp} names.
     *
     * `app` names which (`"audio"`, the audio editor) and `options` how it
     * opens (`{ path, title }`). The window is the host's: its gestures are
     * answered by the application, in the host's process, and reach no
     * script; the script is told `/gui_closed` when it goes. A close of the
     * window with unsaved work asks first, unless the options say
     * `keeps: true`: the script keeps what the window edits.
     *
     * In a page, `element` is the box the window takes, as {@link GuiHost.open}'s
     * is; with none, the window gets a canvas of its own at the size it
     * declares.
     *
     * Rejects with the error the host answered with (a `RangeError` for
     * options it cannot take), and with `ReplyTimeout` past `timeout`, which
     * has no limit by default: the window is answered once its file is open,
     * and a take nobody measured is read whole for that, as long as it is.
     */
    async openApp(
        app: string,
        options: Record<string, unknown> = {},
        timeout: number | null = null,
        { element }: { element?: Stage | null } = {},
    ): Promise<number> {
        if (element != null && this.page === null) {
            throw new Error(
                "this host has windows of its own, not a document to mount " +
                    "into -- an element is only meaningful for a host on this page",
            );
        }
        const answer = await this.app("/gui_app_open", [app, JSON.stringify(options)], timeout);
        const window = Number((answer as { window: number }).window);
        // open until its `/gui_closed`, as a window this client opened is
        this.opened.add(window);
        this.hold(window);
        // **The box it takes**: the host opened it on a canvas of its own,
        // which the element's takes over, the way a view opened into an
        // element draws there.
        if (element != null && this.page !== null && !this.page.docked) {
            const canvas = canvasIn(element);
            if (!(element instanceof HTMLCanvasElement)) this.made.set(window, canvas);
            this.page.attach(window, canvas);
            this.fitted.get(window)?.();
            this.fitted.set(window, this.page.fit(window, element, canvas));
        }
        return window;
    }

    /**
     * `/gui_app_call`: **one call to the application open in window `id`**
     * (an id or a handle), and its answer.
     *
     * `{ member: { verb, ... } }` asks its editor something, or sets
     * something on it; `{ do: { verb, ... } }` is one of its actions,
     * answered when it ends, renders and all, so a save of hours waits for
     * the file to be whole; `{ query: name }` reads its state.
     *
     * Rejects with what the application raised: a `RangeError` for a request
     * it cannot take, a `CommandError` for an operation it refused, an
     * `Error` for a state it is not in any more (its window closed).
     * `timeout` bounds the wait, which has no limit by default, since an
     * action's render takes as long as the take is.
     */
    async callApp(id: number | { id: number }, call: Record<string, unknown>,
        timeout: number | null = null): Promise<unknown> {
        const window = typeof id === "number" ? id : id.id;
        return this.app("/gui_app_call", [["i", window], JSON.stringify(call)], timeout);
    }

    /**
     * `/gui_dock`: **one call to the dock** -- the one surface every window
     * opens in when the host was booted with `dock` -- and the dock as it
     * stands after it.
     *
     * `call` names its `verb`: `{ verb: "layout" }` reads the dock;
     * `{ verb: "restore", layout }` puts back a layout it answered;
     * `{ verb: "select", pane }` shows a pane behind another's tab;
     * `{ verb: "join", pane, of, at }` puts a pane among the tabs of
     * another's group (`at` optional); `{ verb: "split", pane, side, of }`
     * (`side` one of `"left"`, `"right"`, `"top"`, `"bottom"`) puts a pane
     * beside another's group; `{ verb: "pointer", kind, x, y }` (`kind` one
     * of `"press"`, `"move"`, `"release"`, `"context"`, the secondary
     * button's) plays a hand on the dock's surface, on its tabs and dividers
     * or, through them, on a pane, in the surface's device pixels; `{ verb: "fold", pane, folded }` folds the
     * panel holding a pane to its bar, in a column, when its window says
     * `dockFold`, and `folded: false` opens it; `{ verb: "capture", path }` writes the dock's
     * picture; `{ verb: "undock", pane }` takes a pane out -- natively into
     * a window of its own, in a page onto a page of the dock of its own,
     * named after its title -- and `{ verb: "dock", pane }` puts it back.
     *
     * **Pages**: `{ verb: "page", name }` shows a page (made if new);
     * `{ verb: "place", pane }` and `{ verb: "leave", pane }` put a pane on
     * the page shown or take it off; `{ verb: "page_rename", name, to }` and
     * `{ verb: "page_close", name }`. `restore` also takes
     * `{ pages: [...], page: name }`, every page at once.
     *
     * The answer is the dock: `layout` (the layout as data, what `restore`
     * takes), `size`, `panes` (each with its `id`, `title`, whether it is
     * `shown`, its `rect` and its `tab` as `[x, y, w, h]`), `dividers`,
     * `focus`, `out` (the windows taken out), `pages` (each `name` with its
     * `layout`), `page` (the one shown), `page_tabs` and `members` (every pane
     * it holds, on whichever page). Rejects with a `RangeError` for a call it cannot read, a
     * `CommandError` for a move it cannot make, an `Error` when the host has
     * no dock open.
     */
    async dockCall(call: Record<string, unknown>, timeout = 5.0): Promise<Record<string, unknown>> {
        const answer = await this.app("/gui_dock", [JSON.stringify(call)], timeout, "/gui_dock_reply");
        return answer as Record<string, unknown>;
    }

    /**
     * Makes this client **the one that quits the application**: the close of
     * the dock's window, from then on, is one quit and not a close of each
     * pane, and the host asks about it once -- one question listing every
     * document that would lose work, the applications' it holds and the ones
     * this client declares with {@link GuiHost.ownUnsaved}, each with a box
     * to leave it out of the save -- whatever page the dock shows.
     *
     * The hooks are what this client's own end needs:
     *
     * - `quit()` ends the application (frees what it opened, `stop`), once
     *   nothing is left to lose or the question was answered Don't save.
     * - `save(document)` saves one of this client's own documents, as it
     *   declared it -- the window brought forward already, and `null` where
     *   it named none -- and answers whether it is saved; a false answer
     *   calls the quit off. It is called for each one left ticked in the
     *   question, in turn. Without it, there is nothing of the client's to
     *   save.
     * - `unsaved(documents)`, when given, is called with what the host's
     *   applications would lose whenever that changes, so a client knows at
     *   once (`dockCall({ verb: "unsaved" })` asks the same).
     * - `left(kept)`, when given, is called once with what this client kept
     *   with {@link GuiHost.ownKept} in a run that ended without its end -- a
     *   crash, the machine gone, a page reloaded -- a list with what each such
     *   run kept last, as it was handed over. It is not called when there is
     *   nothing.
     *
     * From this call on, the host also keeps what its applications would
     * lose, and opens it again in a later run, not saved, when this one ends
     * without its end; a quit that went through the question leaves nothing.
     *
     * A close the client leaves unanswered is closed anyway at the second, so
     * a script that stopped answering does not keep the dock open.
     */
    async onQuit(
        quit: () => void,
        save: ((document: OwnDocument) => boolean | Promise<boolean>) | null = null,
        unsaved: ((documents: UnsavedDocument[]) => void) | null = null,
        left: ((kept: unknown[]) => void) | null = null,
        timeout = 5.0,
    ): Promise<Record<string, unknown>> {
        this.quitHooks = { quit, save, unsaved, left };
        return this.dockCall({ verb: "own_quit" }, timeout);
    }

    /**
     * Declares **this client's own documents that a quit would lose work
     * in** -- the whole list, each time it changes -- for the host's one
     * question ({@link GuiHost.onQuit}). Each is the window that shows it,
     * which the host brings forward as it is saved, and its title; or its
     * title alone, for one no window shows. Sent without waiting.
     */
    ownUnsaved(documents: (UnsavedDocument | string)[]): void {
        this.send("/gui_dock", 0, JSON.stringify({ verb: "own_unsaved", unsaved: documents }));
    }

    /**
     * Hands the host **what this client wants back if the program ends
     * without its end** -- anything JSON holds, such as the text of its
     * unsaved files -- in place of what it handed before; `null` once there
     * is nothing to lose. The next run's {@link GuiHost.onQuit} is told it by
     * its `left` hook, and says with its first `ownKept` what it keeps of it.
     * A host started `--headless` keeps nothing. Sent without waiting.
     */
    ownKept(kept: unknown): void {
        this.send("/gui_dock", 0, JSON.stringify({ verb: "own_kept", kept: kept ?? null }));
    }

    /**
     * The dock's layout as data -- splits whose leaves are groups of tabs --
     * which {@link GuiHost.dockRestore} puts back. See {@link GuiHost.dockCall}.
     */
    async dockLayout(timeout = 5.0): Promise<Record<string, unknown>> {
        return (await this.dockCall({ verb: "layout" }, timeout)).layout as Record<string, unknown>;
    }

    /**
     * Puts back a layout {@link GuiHost.dockLayout} answered: a pane it names
     * that the dock does not hold is left out, and one it does not name is
     * added as a column of its own. Answers the dock, as
     * {@link GuiHost.dockCall} does.
     */
    async dockRestore(layout: Record<string, unknown>, timeout = 5.0): Promise<Record<string, unknown>> {
        return this.dockCall({ verb: "restore", layout }, timeout);
    }

    /**
     * Writes the dock's picture -- every shown pane, its tabs and its
     * dividers -- to `path` as a PNG, and answers the path once the file is
     * whole. A path means what it means to {@link GuiHost.capture}.
     */
    async dockCapture(path: string, timeout = 5.0): Promise<string> {
        return String((await this.dockCall({ verb: "capture", path: sentPath(path, this.connection) }, timeout)).path);
    }

    /**
     * One request of the application door (or the dock's, which answers the
     * same way), and the value it answered.
     */
    private async app(addr: string, args: MsgArg[], timeout: number | null,
        answers = "/gui_app_reply"): Promise<unknown> {
        const seq = ++this.appSeq;
        const reply = this.awaitReply(
            (msg) => msg.addr === answers && Number(msg.args[0]) === seq,
            timeout,
            `${answers} ${seq}`,
        );
        this.send(addr, ["i", seq], ...args);
        const answer = JSON.parse(String((await reply).args[1])) as {
            ok?: unknown; error?: { type?: string; message?: string };
        };
        if (answer.error !== undefined) {
            const message = String(answer.error.message ?? "");
            switch (answer.error.type) {
                case "value": throw new RangeError(message);
                case "command": throw new CommandError(message);
                default: throw new Error(message);
            }
        }
        return answer.ok;
    }

    /**
     * `/gui_clipboard <json>` -- put a clipboard document on the host's
     * clipboard: what an owner copies when the host could not read the span
     * itself (a take drawn from a summary, named by the takes it is made of).
     */
    clipboard(doc: string): void {
        this.send("/gui_clipboard", doc);
    }

    headClock(
        id: number | { readonly id: number },
        which: "device" | "transport",
        transport = 0,
    ): void {
        const target = typeof id === "number" ? id : id.id;
        if (which === "transport" && transport !== 0) {
            this.send("/gui_headClock", ["i", target], which, ["i", Math.trunc(transport)]);
        } else {
            this.send("/gui_headClock", ["i", target], which);
        }
    }

    /**
     * Walks `node` (whose id is `nodeId`) and returns **a copy** carrying the
     * ids: every id-less descendant gets a fresh one, each id's children are
     * recorded (the subtree `free` recycles), and name -> id is collected. The
     * root carries no id in the tree -- it is the `/gui_def` argument -- so its
     * id is passed in.
     *
     * It copies rather than writing into the caller's tree because **an id
     * names a live widget and a view is a definition**: one view opens as many
     * times as you like, each window with ids of its own. Copying is also what
     * makes the same subtree nested twice work -- node identity never enters,
     * so the two places get two id runs and the host is not told to build one
     * widget twice.
     *
     * A duplicate `name` is refused here as well as where a view is built: a
     * hand-written object literal reaches this walk without passing a builder,
     * and a shadowed widget would draw and be unreachable.
     */
    private stamp(
        node: GuiNode,
        nodeId: number,
        names: Map<string, number>,
        controls: Map<number, string>,
        blobs: Uint8Array[],
        blobBase: number,
        params: Map<number, [Param | null, Record<string, unknown>]>,
        outer: ReadonlyMap<Param, number> = new Map(),
    ): GuiNode {
        if (typeof node.name === "string" && node.name) {
            if (names.has(node.name)) {
                throw new Error(
                    `duplicate widget name "${node.name}" in one tree -- a name is ` +
                        "how this client addresses a widget, so two widgets cannot " +
                        "share one.",
                );
            }
            names.set(node.name, nodeId);
        }
        const control = node instanceof View ? node.control : null;
        if (control !== null && control !== undefined) {
            controls.set(nodeId, (control as { name: string }).name);
        }
        const out: GuiNode = { type: node.type };
        for (const [key, value] of Object.entries(node)) {
            if (key !== "children") out[key] = value;
        }
        if (node instanceof View) {
            for (const { source } of node.sources) {
                source.addLive(this, nodeId);
                const held = this.sources.get(nodeId);
                if (held === undefined) this.sources.set(nodeId, [source]);
                else held.push(source);
                // A blob source rides its bytes beside the JSON, and the index
                // is where they land in *this* message -- which is why nobody
                // has to keep `blob: 0` in step with the open call by hand.
                const bytes = source.bytes;
                if (bytes !== null) {
                    out.blob = blobBase + blobs.length;
                    blobs.push(bytes);
                }
            }
        }
        const childIds: number[] = [];
        const scope = new Map(outer);
        for (const own of node instanceof View ? node.ownParams : []) {
            const id = this.allocId();
            scope.set(own, id);
            childIds.push(id);
            params.set(id, [null, own.document(id)]);
        }
        const named = (value: unknown): unknown => {
            if (!(value instanceof Param)) return value;
            let id = scope.get(value);
            if (id === undefined) {
                id = value.idOn(this, () => this.allocId());
                this.params.set(id, value);
                params.set(id, [value, value.document(id)]);
                if (value.control !== null) controls.set(id, value.control.name);
            }
            return { param: id };
        };
        for (const [key, value] of Object.entries(out)) out[key] = named(value);
        if (out.axes !== undefined) out.axes = _namedAxes(out.axes, named);
        const stamped: GuiNode[] = [];
        for (const child of node.children ?? []) {
            const cid = child.id ?? this.allocId();
            childIds.push(cid);
            const sub = this.stamp(
                child, cid, names, controls, blobs, blobBase, params, scope,
            );
            sub.id = cid;
            stamped.push(sub);
        }
        if (stamped.length > 0) out.children = stamped;
        this.children.set(nodeId, childIds);
        return out;
    }

    /** Frees parameter `id` and gives its id back. @internal */
    forgetParam(id: number): void {
        this.params.delete(id);
        this.send("/gui_free", ["i", id]);
        this.alloc.free(id);
    }

    /**
     * Answers a report of parameter `id`, with the value it has where it is
     * not the one reported. It names no version: a parameter is no document.
     *
     * @internal
     */
    answerParam(seq: number, id: number, value: ParamValue | undefined): void {
        if (value === undefined) {
            this.send("/gui_ack", ["i", seq]);
            return;
        }
        const set = [["i", id] as MsgArg, ...setArgs({ value: value as PropValue })];
        this.connection.send(encodeImmediateBundle([
            { addr: "/gui_set", args: set.map(oscArg) },
            { addr: "/gui_ack", args: [oscArg(["i", seq])] },
        ]));
    }

    /**
     * Returns `id`'s subtree ids to the pool and forgets its child map and
     * handlers. With `keepRoot` the root id stays allocated (a redefine
     * reuses it); a hand-picked id below the base was never allocated, so the
     * pool ignores it.
     */
    private recycleSubtree(id: number, keepRoot: boolean): void {
        for (const child of this.children.get(id) ?? []) {
            this.recycleSubtree(child, false);
        }
        for (const held of this.sources.get(id) ?? []) held.dropLive(this, id);
        this.sources.delete(id);
        this.children.delete(id);
        this.onEventHandlers.delete(id);
        this.onInterfaceHandlers.delete(id);
        if (keepRoot) return;
        this.onClosedHandlers.delete(id);
        this.handles.delete(id);
        this.alloc.free(id);
    }

    /**
     * `/gui_server` -- points the host at the audio server it is a client
     * of: its client leg to `server`, the shared-memory segment `shm` it
     * maps where it can, and `idShare`, its share of that server's ids. What
     * a booted host is given as it starts, for one this handle attached to:
     * how a session wires a host it did not open, an editor's, to its own
     * server.
     */
    server(server: string, { shm, idShare }: { shm?: string | null; idShare?: IdShare | null } = {}): void {
        const share = idShare ? `${idShare.index}/${idShare.of}` : "";
        this.send("/gui_server", server, shm ?? "", share);
    }

    /**
     * Closes a window opened with `open` (or any widget subtree): `/gui_free`
     * frees the subtree and, for a `window` root, its window.
     */
    close(id: number): void {
        this.fitted.get(id)?.();
        this.fitted.delete(id);
        this.free(id);
        this.opened.delete(id);
        this.unmount(id);
        this.notifyWaiters();
    }

    /** The canvas this host made for window `id`, taken off the page. */
    private unmount(id: number): void {
        this.made.get(id)?.remove();
        this.made.delete(id);
    }

    /**
     * `window`, which the host opened for this client without a `/gui_app_open`
     * of its own (a box's roll), held open until its `/gui_closed`.
     *
     * @internal
     */
    holdOpen(window: number): void {
        this.opened.add(window);
        this.hold(window);
    }

    /** Whether `id` is a window this host opened and has not seen close. */
    isOpen(id: number): boolean {
        return this.opened.has(id);
    }

    /**
     * The application's clock over the page's loop -- seconds, and where
     * anything that touches a window belongs: an animation, a periodic
     * read-out, a follow-up to a gesture. `appClock()` reaches the ambient
     * host's.
     *
     * One per host, built on first use. The reference client builds it over the
     * `EventLoop` that host started; a page is that loop already, which is the
     * whole of the difference.
     */
    get clock(): AppClock {
        if (this.appClock === null) this.appClock = new AppClock();
        return this.appClock;
    }

    /**
     * Resolves when every window this host opened has been closed, or when
     * `timeout` seconds pass -- `true` for the first, `false` for the second.
     * With nothing open it resolves at once.
     *
     * **The page's answer to the reference client's `wait`**, and the shape is
     * where the two differ rather than the meaning. There a *script* must not
     * exit while a window is on screen, so `wait` blocks a thread; a page never
     * exits and has one thread it must never block, so the same verb is a
     * promise. What both mean is "tell me when the windows are gone", and
     * neither is something the caller has to poll for.
     */
    wait(timeout?: number): Promise<boolean> {
        return this.waitWhile(() => this.opened.size > 0, timeout);
    }

    /**
     * Resolves when `pred()` goes false, or on `timeout` seconds -- the shared
     * body of {@link GuiHost.wait} and of every `wait` on something that opens
     * a window.
     *
     * It is **not** a poll: the checks run when a window actually goes away,
     * which is the only thing any of these predicates depends on.
     */
    waitWhile(pred: () => boolean, timeout?: number): Promise<boolean> {
        if (!pred()) return Promise.resolve(true);
        return new Promise((resolve) => {
            let timer: ReturnType<typeof setTimeout> | undefined;
            const finish = (answer: boolean): void => {
                this.waiters.delete(check);
                if (timer !== undefined) clearTimeout(timer);
                resolve(answer);
            };
            const check = (): void => {
                if (!pred()) finish(true);
            };
            this.waiters.add(check);
            if (timeout !== undefined) {
                timer = setTimeout(() => finish(!pred()), timeout * 1000);
            }
        });
    }

    /** A window went away: let whoever was waiting for it look again. */
    private notifyWaiters(): void {
        for (const check of [...this.waiters]) check();
    }

    /** Closes every window still open through `open`. */
    closeAll(): void {
        for (const id of [...this.opened]) this.close(id);
    }

    /**
     * `/gui_ack <seq> <docVersion> [<source> <generation>...] [<reason>]` -- answer
     * the edits the host emitted, up to `seq`.
     *
     * The reply `/gui_event` never had. Without it the host cannot tell an edit
     * the owner **refused** from one it took, so it goes on drawing what the
     * hand did -- and cannot tell which of two gestures in flight an answer
     * belongs to.
     *
     * There is no success flag, because there is nothing to branch on: the
     * values the owner decided ride as ordinary `set` calls **in the same
     * bundle** (see `push`), and *applied*, *applied transformed* and *refused*
     * are the same message -- a refusal is simply the previous value pushed
     * back. Send it **always**, including when nothing changed.
     */
    ack(
        seq: number,
        docVersion = 0,
        generations: readonly (readonly [number, number])[] = [],
        reason?: string,
    ): void {
        this.send("/gui_ack", ...ackArgs(seq, docVersion, generations, reason));
    }

    /**
     * The state the owner decided, plus the acknowledgement, as **one bundle**.
     *
     * The whole thing is one packet, which the host reads as a unit: the
     * acknowledgement first, which takes what was reported, and then these
     * values, which say what it is instead.
     */
    push(
        seq: number,
        sets: readonly (readonly [number, Record<string, PropValue>])[],
        docVersion = 0,
        generations: readonly (readonly [number, number])[] = [],
        reason?: string,
    ): void {
        const messages: [string, MsgArg[]][] = sets.map(([id, props]) => [
            "/gui_set",
            [["i", id] as MsgArg, ...setArgs(props as Record<string, PropValue>)],
        ]);
        messages.push([
            "/gui_ack",
            ackArgs(seq, docVersion, generations, reason),
        ]);
        this.connection.send(
            encodeImmediateBundle(
                messages.map(([addr, args]) => ({ addr, args: args.map(oscArg) })),
            ),
        );
    }

    /**
     * `/gui_set <id> <k> <v> ...` -- update one live widget. A value that is
     * logically an array or a table (a curve's break-points, a theme) rides
     * as its **JSON string**, since an OSC key/value is a scalar.
     *
     * Prop names are written the way the builders take them and go out the
     * way the wire wants them (`windowMs` -> `window_ms`), which is the
     * package's standing rule -- the options are TypeScript's, the props are
     * the wire's. A name already in wire form passes through untouched, so
     * `set({ ruler: "off" })` is what it always was.
     */
    set(id: number, props: Record<string, PropValue>): void {
        this.send("/gui_set", ["i", id], ...setArgs(props));
    }

    /**
     * `/gui_set <id> focus 1` -- point the keyboard at this widget (`on: false`
     * gives the focus up).
     *
     * The focused widget is the only one keys reach, and there is one focus per
     * host. The user moves it by clicking or with Tab; this is the page's way,
     * for a field that should be ready to type into the moment its window
     * opens. A widget that reads no keyboard refuses it, and the move is
     * reported back as a `"focus"` event on both the widget that gained it and
     * the one that lost it.
     */
    focus(id: number, on = true): void {
        this.set(id, { focus: on ? 1 : 0 });
    }

    /**
     * `/gui_free <id>` -- free a widget and its subtree, returning its ids to
     * the pool (the client-side mirror of the host freeing the subtree).
     */
    free(id: number): void {
        this.send("/gui_free", ["i", id]);
        this.recycleSubtree(id, false);
    }

    /**
     * `/gui_bind <id> "server" <address> <prefix...>` -- forward this widget's
     * value **straight to the audio server**, bypassing this script.
     *
     * On every change the host sends `address` (an OSC path like `/node_set` or
     * `/bus_set`) with the fixed `prefix` arguments followed by the widget's
     * value -- `bind(id, "/node_set", node.id, "freq")` makes the widget send
     * `/node_set <node> freq <value>` itself, so the control responds with no
     * round trip through the page's script (the low-latency path). A bound
     * widget stops emitting `/gui_event`; `unbind` restores it. The host must
     * have a server leg for the value to arrive -- in the browser that is the
     * in-page engine (wired by `guiHost()`) or a `--ws` server.
     */
    bind(id: number, address: string, ...prefix: (number | string)[]): void {
        this.send("/gui_bind", ["i", id], "server", address, ...prefix);
    }

    /**
     * `/gui_bind <id>` (no target) -- remove a widget's binding, so its value
     * flows back to this script as `/gui_event` again.
     */
    unbind(id: number): void {
        this.send("/gui_bind", ["i", id]);
    }

    /**
     * `/gui_query <id>` -> the `/gui_info` reply. Rejects with `ReplyTimeout`
     * if the host does not answer; an **empty** `type` means no such widget.
     *
     * What the widget **is now**: the props it was defined with, with every
     * edit the user has made since laid over them -- a dragged control's value,
     * a moved clip's `offset`/`dur`, an edited curve's `points` -- so this is
     * how a page reads back what a gesture did without listening for the event
     * that announced it. Scalars only (the reply is flat OSC arguments); an
     * edited structure comes back as the JSON string its own `set` accepts.
     *
     * The default wait is the Python client's second: a host that is up
     * answers a query off its own event loop, and one that is not will not
     * answer in five either. `null` waits with no limit, as a query behind a
     * script's step on an application's window does: that step's render
     * takes as long as the take is.
     */
    async query(id: number, timeout: number | null = 1.0): Promise<WidgetInfo> {
        const reply = this.awaitReply(
            (msg) => msg.addr === "/gui_info" && Number(msg.args[0]) === id,
            timeout,
            `/gui_info for widget ${id}`,
        );
        this.send("/gui_query", ["i", id]);
        const args = (await reply).args;
        const props: WidgetInfo["props"] = {};
        for (let i = 2; i + 1 < args.length; i += 2) {
            props[String(args[i])] = args[i + 1] as WidgetInfo["props"][string];
        }
        return { type: String(args[1] ?? ""), props };
    }

    /**
     * A `WidgetHandle` for an id this client did not build (a widget of a
     * `load`-ed def, or one whose id you picked elsewhere).
     */
    widget(id: number): WidgetHandle {
        return new WidgetHandle(this, id);
    }

    // ---- the inbound stream ----

    /**
     * Registers (or, with `null`, clears) the `WidgetHandle.onEvent` callback
     * for a widget id. Called through the handles; public so a script holding
     * a bare id can reach it too.
     */
    setEventHandler(id: number, handler: ((...args: EventArgs) => void) | null): void {
        if (handler === null) this.onEventHandlers.delete(id);
        else this.onEventHandlers.set(id, handler);
    }

    /**
     * Registers (or, with `null`, clears) an interface-event callback
     * (`WidgetHandle.onPress` / `onRelease` / `onClick`) for a widget id.
     */
    setInterfaceHandler(id: number, tag: string, handler: (() => void) | null): void {
        const table = this.onInterfaceHandlers.get(id);
        if (handler === null) {
            table?.delete(tag);
            if (table !== undefined && table.size === 0) this.onInterfaceHandlers.delete(id);
            return;
        }
        if (table === undefined) this.onInterfaceHandlers.set(id, new Map([[tag, handler]]));
        else table.set(tag, handler);
    }

    /**
     * What the application in window `id` left it as when it closed (the
     * multitrack's, as the document's JSON), once; `null` when it said
     * nothing.
     *
     * @internal
     */
    closedWith(id: number): unknown {
        const left = this.left.get(id) ?? null;
        this.left.delete(id);
        return left;
    }

    /** The session window `id` let go of when it closed, as a `/gui_app_open` snapshot takes it (its contents, file and last save), once; `null` when it said none. @internal */
    closedSnapshot(id: number): unknown {
        const snapshot = this.leftSnapshot.get(id) ?? null;
        this.leftSnapshot.delete(id);
        return snapshot;
    }

    /** Registers (or clears) the `WindowHandle.onClosed` callback for a window. */
    setClosedHandler(id: number, handler: (() => void) | null): void {
        if (handler === null) this.onClosedHandlers.delete(id);
        else this.onClosedHandlers.set(id, handler);
    }

    /**
     * Subscribes to every decoded inbound message (`/gui_event`,
     * `/gui_closed`, `/gui_info`); returns the unsubscribe. The seam a
     * responder layer builds on -- the per-widget callbacks are the ordinary
     * way in.
     */
    onMessage(handler: (msg: OscMessage) => void): () => void {
        this.handlers.add(handler);
        return () => this.handlers.delete(handler);
    }

    /**
     * Resolves with the first inbound message `match` accepts, or rejects
     * with `ReplyTimeout`. Registered *before* whatever send provokes it, so
     * a fast host cannot outrun it.
     */
    private awaitReply(
        match: (msg: OscMessage) => boolean,
        timeout: number | null,
        what: string,
    ): Promise<OscMessage> {
        return new Promise((resolve, reject) => {
            const entry: Pending = {
                match,
                resolve,
                reject,
                timer: timeout === null ? undefined : setTimeout(() => {
                    this.pending.delete(entry);
                    reject(new ReplyTimeout(`no ${what} within ${timeout}s`));
                }, timeout * 1000),
            };
            this.pending.add(entry);
        });
    }

    private dispatch(packet: Uint8Array): void {
        let messages: OscMessage[];
        try {
            messages = decodePacket(packet);
        } catch (error) {
            console.warn(`clausters: undecodable host packet: ${String(error)}`);
            return;
        }
        for (const msg of messages) {
            log.debug("<- %s %s", msg.addr, msg.args);
            // **What a hand does to a parameter waits for the turn's end**, with
            // whatever else of it comes meanwhile: a handler slower than the
            // hand is given where the hand is, and not every place it was. Any
            // other message is handed on after what waits, so the order stands.
            if (this.ofParam(msg)) {
                this.waiting.push(msg);
                this.turn ??= setTimeout(() => this.handWaiting());
                continue;
            }
            this.handWaiting();
            for (const p of [...this.pending]) {
                if (p.match(msg)) {
                    this.pending.delete(p);
                    clearTimeout(p.timer);
                    p.resolve(msg);
                }
            }
            // **The subscribers first, then the handles.** An owner of data
            // plugs in through `onMessage` -- an editor applies an edit there --
            // and a script's `onEvent` on the same widget must see the structure
            // as the gesture left it, not as it was a moment before. Same order
            // as the reference client's `deliver`.
            for (const handler of [...this.handlers]) handler(msg);
            this.route(msg);
        }
    }

    /** Whether `msg` is a report of a parameter of this client's. */
    private ofParam(msg: OscMessage): boolean {
        return msg.addr === "/gui_event" && msg.args.length > 3
            && this.params.has(Number(msg.args[0]));
    }

    /** Hands on the reports of parameters that wait, less what is moot. */
    private handWaiting(): void {
        clearTimeout(this.turn);
        this.turn = undefined;
        const waiting = this.waiting.splice(0);
        const moot = waiting.length < 2 ? [] : JSON.parse(editingMoot(JSON.stringify(
            waiting.map(({ args }) => {
                const id = Number(args[0]);
                return _phaseOf(args.slice(3)) === "change" ? { state: id } : { act: id };
            }),
        ))) as boolean[];
        waiting.forEach((msg, n) => {
            if (moot[n]) return;
            for (const handler of [...this.handlers]) handler(msg);
            this.route(msg);
        });
    }

    /**
     * Routes one inbound message to the handle callback registered for its id
     * (`onEvent` for `/gui_event`, `onClosed` for `/gui_closed`). A
     * `/gui_closed` also drops the window from the open set.
     */
    private route(msg: OscMessage): void {
        if (msg.addr === "/gui_event" && msg.args.length > 0) {
            // `<id> <seq> <version> <payload...>`: the stamp and the version the
            // edit was made against are the second and third arguments of every
            // event, before any tag, so one rule reads them all. A handler is
            // given the payload -- those two are this client's bookkeeping, and
            // `ack` is what answers them.
            this.lastSeq = msg.args.length > 1 ? Number(msg.args[1]) : 0;
            this.lastVersion = msg.args.length > 2 ? Number(msg.args[2]) : 0;
            const wid = Number(msg.args[0]);
            const payload = msg.args.slice(3);
            const shared = this.params.get(wid);
            if (shared !== undefined && payload.length > 0) {
                shared.reported(this, wid, this.lastSeq, payload);
                return;
            }
            // The interface events first, and they are *also* handed to
            // `onEvent`: that verb is the raw stream, so a script that reads
            // everything keeps reading everything.
            if (payload.length === 1 && typeof payload[0] === "string"
                && INTERFACE_EVENTS.includes(payload[0])) {
                this.onInterfaceHandlers.get(wid)?.get(payload[0])?.();
            }
            const handler = this.onEventHandlers.get(wid);
            if (handler) handler(...(payload as EventArgs));
        } else if (msg.addr === "/gui_dock_quit") {
            const hooks = this.quitHooks;
            const asked = msg.args.length > 0 ? JSON.parse(String(msg.args[0])) : {};
            if (hooks && asked.do === "save") {
                void (async () => {
                    const document = { window: asked.window ?? null, title: String(asked.title ?? "") };
                    const saved = hooks.save ? Boolean(await hooks.save(document)) : true;
                    this.send("/gui_dock", 0, JSON.stringify({ verb: "saved", saved }));
                })();
            } else if (hooks && asked.do === "quit") {
                hooks.quit();
            }
        } else if (msg.addr === "/gui_dock_unsaved") {
            const said = msg.args.length > 0 ? JSON.parse(String(msg.args[0])) : {};
            this.quitHooks?.unsaved?.((said.unsaved ?? []) as UnsavedDocument[]);
        } else if (msg.addr === "/gui_dock_left") {
            const said = msg.args.length > 0 ? JSON.parse(String(msg.args[0])) : {};
            this.quitHooks?.left?.((said.kept ?? []) as unknown[]);
        } else if (msg.addr === "/gui_closed" && msg.args.length > 0) {
            const id = Number(msg.args[0]);
            if (msg.args.length > 1) this.left.set(id, JSON.parse(String(msg.args[1])));
            if (msg.args.length > 2) this.leftSnapshot.set(id, JSON.parse(String(msg.args[2])));
            this.opened.delete(id);
            this.apps.delete(id);
            this.fitted.get(id)?.();
            this.fitted.delete(id);
            this.unmount(id);
            this.onClosedHandlers.get(id)?.();
            // Last, so an editor's own `windowId` (cleared by the subscription
            // above) and this set agree before anybody waiting is woken.
            this.notifyWaiters();
        }
    }

    /**
     * Sends one `/gui_*` message. Arguments are tagged by position where the
     * protocol fixes the type (an id is an int) and by inference otherwise.
     */
    private send(addr: string, ...args: MsgArg[]): void {
        log.debug("-> %s %s", addr, args);
        this.connection.send(encodeMessage(addr, args.map(oscArg)));
    }

    /**
     * Detaches this client from its connection (the connection itself, and
     * any shared in-page host, keep running) -- `close` is the *window* verb
     * here, as it is in the protocol. Pending queries reject. On a host it
     * attached to, the applications' windows this client holds are let go
     * of first, as {@link GuiHost.releaseApp} lets one go: they go on as the
     * host's own, with their work, for the next client to take.
     */
    stop(): void {
        if (ambientHost() === this) setAmbientHost(null);
        // **what it holds is let go of**, answered to nobody: the client is
        // going. A host it booted ends with it.
        try {
            if (!this.ownsInstance) {
                for (const window of this.apps) this.send("/gui_app_release", ["i", 0], ["i", window]);
            }
        } catch (error) {
            // a connection closed already: the host heard the client go
            log.debug("letting go on stop: %s", error);
        }
        this.apps.clear();
        this.stopRenewing();
        for (const dispose of this.fitted.values()) dispose();
        this.fitted.clear();
        this.conn?.removeReply(this.listener);
        // A host this handle booted is this handle's to release; one it
        // attached to keeps drawing, windows and all -- the reference client's
        // rule, where `stop` ends a booted process and lets an attached one be.
        if (this.ownsInstance) this.instance?.close();
        for (const p of this.pending) {
            clearTimeout(p.timer);
            p.reject(new ReplyTimeout("the host client was closed"));
        }
        this.pending.clear();
        this.handlers.clear();
        // Detached, this client reaches none of its windows any more: they
        // read as closed, so a read-out ticking on one stops and a `wait`
        // on them returns, as both do when the reference client's host stops.
        this.opened.clear();
        this.notifyWaiters();
    }
}

/**
 * A `/gui_set`'s arguments for one props object -- the same shaping `set` does,
 * factored out because `push` bundles several of them with an acknowledgement.
 */
function setArgs(props: Record<string, PropValue>): MsgArg[] {
    const args: MsgArg[] = [];
    for (const [key, value] of Object.entries(props)) {
        args.push(wireProp(key), wireValue(value));
    }
    return args;
}

/**
 * One `/gui_set` value as the wire takes it.
 *
 * A **structural** value has no OSC type at all and rides as its JSON string.
 * A **boolean** rides as `1`/`0`: OSC's own boolean tags carry no argument, so
 * a flag prop has always been an int there and the builders emit one --
 * `set({ fills: false })` is what a reader of `fills: true` in a builder will
 * write, so it has to mean the same thing.
 */
function wireValue(value: PropValue): MsgArg {
    if (typeof value === "boolean") return ["i", value ? 1 : 0];
    // Bulk samples ride as the blob they are: the one payload a scalar wire
    // cannot spell out, and the reason a source past the inline ceiling can
    // still change what a live widget draws.
    if (value instanceof Uint8Array) return value;
    if (typeof value === "object" && value !== null) return JSON.stringify(value);
    // **A number is never narrowed**: a fraction rides as a double, since a
    // float holds a frame of a take of minutes only, and an integer past what
    // an int32 counts as a long.
    if (typeof value === "number" && !Number.isInteger(value)) return ["d", value];
    return value;
}

/** A `/gui_ack`'s arguments: the stamp, the document version, the source
 * generations that moved, and an optional reason. */
function ackArgs(
    seq: number,
    docVersion: number,
    generations: readonly (readonly [number, number])[],
    reason?: string,
): MsgArg[] {
    const args: MsgArg[] = [["i", Math.trunc(seq)], ["i", Math.trunc(docVersion)]];
    for (const [source, generation] of generations) {
        args.push(["i", Math.trunc(source)], ["i", Math.trunc(generation)]);
    }
    if (reason !== undefined) args.push(reason);
    return args;
}
