/* tslint:disable */
/* eslint-disable */

/**
 * The binding surface JS holds: feed OSC packets / GuiDefs in, drain events out,
 * and connect the audio-server WebSocket. It reaches the running app through the
 * event-loop proxy and shares the outbox queue.
 *
 * One bridge is one host instance. A page that calls [`start`] once -- every
 * served page -- never sees the distinction; one that calls it again gets a
 * second host that shares nothing with the first.
 */
export class GuiBridge {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    /**
     * Gives one `window`-rooted def its own `<canvas>`, which the caller
     * created and the document places.
     *
     * This is the browser's answer to the desktop's window manager: on the
     * desktop `clausters-gui` opens a window per def and the system places it;
     * in a tab the canvas is an element and **the document places it** -- CSS,
     * the order of the markup. Attach before feeding the def's `/gui_def`, so
     * the first frame draws into the right surface. Attaching a def that
     * already has a canvas replaces it.
     *
     * A page that never calls this still works: a `/gui_def` with no canvas
     * gets one appended to `<body>`, the older single-canvas posture.
     */
    attach(def_id: number, canvas: HTMLCanvasElement): void;
    /**
     * Closes this host: its canvases, GPU slots, tick and audio-server leg go,
     * and the page's other instances carry on.
     *
     * A page that holds one host for as long as it lives never needs this --
     * which is why nothing called it while a page could hold only one. A
     * caller that opens hosts over time does: an abandoned instance keeps its
     * WebSocket open, its `setInterval` running and its GPU surfaces alive,
     * none of which the loop will collect on its own.
     *
     * Sending through the bridge afterwards is harmless and does nothing.
     */
    close(): void;
    /**
     * Attaches the host's audio-server leg to the **in-page engine**: every
     * outbound OSC packet (bound-widget values, `/bus_stream`/`/bus_tapStream`
     * subscriptions, buffer fetches, `/clock_query`) is handed to `send` as a
     * `Uint8Array`; the page forwards it to the engine and feeds the engine's
     * replies back through [`server_reply`](Self::server_reply).
     */
    connect_page(send: Function): void;
    /**
     * Attaches the host's audio-server leg to a `--ws` server `url`, so a bound
     * widget forwards straight to it (the bypass path, in the browser).
     */
    connect_server(url: string): void;
    /**
     * Convenience: build and feed a `/gui_def <id> <json>` from a GuiDef JSON
     * string -- the same JSON the Python builders emit, so a page needs no OSC
     * encoder of its own.
     */
    def(id: number, json: string): void;
    /**
     * Frees a def's canvas: its GPU surface and every derived resource go. The
     * `<canvas>` element itself is the page's, to remove or reuse.
     */
    detach(def_id: number): void;
    /**
     * **Gives the host one canvas for every window**: from now on each
     * `window`-rooted def is a pane of a dock drawn into `canvas`, side
     * by side with the others, instead of a canvas of its own -- and so is
     * every window already open. The page sizes the canvas with
     * [`resize_dock`](Self::resize_dock), as it sizes a def's.
     */
    dock(canvas: HTMLCanvasElement): void;
    /**
     * Samples the page decoded, installed as the engine's buffer `index`
     * (interleaved, `channels` wide, at `rate`): answered to
     * [`on_engine`](Self::on_engine) as `("samples", token, null)`, or with
     * why not.
     */
    engineSamples(token: number, index: number, channels: number, rate: number, samples: Float32Array): void;
    /**
     * One OSC packet from the page's client `peer` for the applications'
     * engine, which opens it first if it has not; its replies come back to
     * [`on_engine`](Self::on_engine) under the same tag.
     */
    engineSend(peer: number, packet: Uint8Array): void;
    /**
     * Feeds one raw OSC packet (e.g. a `/gui_def`/`/gui_set`/`/gui_bind`) to the
     * host, exactly as the WS wire format delivers it (one packet per call),
     * from the page's own script.
     *
     * # Errors
     * When there is no memory for it: it is not read, and what is open stays.
     */
    feed(packet: Uint8Array): void;
    /**
     * Feeds one packet from **client `peer`** of the page, a number above
     * zero the page gives each client it links to the host: what answers the
     * packet, and the events of the windows it defines, are drained with
     * that number ([`poll_for`](Self::poll_for)), so each reaches its own
     * client.
     *
     * # Errors
     * As [`feed`](Self::feed).
     */
    feedFrom(peer: number, packet: Uint8Array): void;
    /**
     * Takes share `index` of `of` of the audio server's node ids, buses and
     * buffers -- the browser form of the native `--id-share`, given by
     * whoever starts this host on an engine a client allocates on too.
     */
    id_share(index: number, of: number): void;
    /**
     * Feeds the bytes of one MIDI message to the host, as a device would
     * deliver them: every element that reads live MIDI (a roll with
     * `midi_in`) takes the note, and so does an application that hears or
     * records it.
     *
     * The host listens to the browser's own inputs by itself, so a page
     * calls this only for MIDI that comes from somewhere else -- another
     * program's output arriving over a socket, a keyboard drawn on the page.
     * It is the page's form of routing into the desktop host's port, and a
     * roll or a track that chose one input does not hear it.
     */
    midi(bytes: Uint8Array): void;
    /**
     * Draws the host's windows with `samples`x multisampling -- the browser
     * form of the native `[gui] msaa` / `--msaa`, and the same bounded
     * capability: `1` (the default) draws the flat picture, a higher count
     * smooths every edge in the pass at the cost of one multisampled
     * attachment per canvas. A count the GPU does not offer for the surface
     * format falls back to `1` with a message.
     *
     * It applies to canvases attached **after** it, since every pipeline in a
     * pass agrees on the count: call it before mounting, and re-attach a
     * canvas to change it.
     */
    msaa(samples: number): void;
    /**
     * **Who hears the applications' engine**: `listener(kind, id, value)` is
     * called with `("reply", peer, bytes)` for each reply to a client and
     * `("samples", token, null or why not)` for each install.
     */
    onEngine(listener: Function): void;
    /**
     * Pops the next outbound OSC packet (`/gui_event`/`/gui_closed`/`/gui_info`)
     * for the page to decode, or `undefined` when the queue is empty.
     */
    poll(): Uint8Array | undefined;
    /**
     * Pops the next outbound packet with **the client it is for**: `0` for
     * every client of the page (the page's own script's, and what is
     * nobody's in particular), another number for the one client fed with it
     * ([`feed_from`](Self::feed_from)). `undefined` when the queue is empty.
     */
    pollFor(): Polled | undefined;
    /**
     * Sizes a canvas in **device pixels**, with the **scale** those pixels were
     * measured at -- a component's `ResizeObserver` box times
     * `devicePixelRatio`, and that ratio. The host never reads the DOM: the
     * element owns its box and reports the pixels.
     *
     * Both halves are needed and neither substitutes for the other. The
     * backing store is device pixels, so the surface takes the product; the
     * widget sizes a GuiDef declares are **logical**, so resolving them takes
     * the ratio -- and a product cannot be un-multiplied. A page that already
     * scales its box by `devicePixelRatio` passes the same ratio here.
     */
    resize(def_id: number, width: number, height: number, scale: number): void;
    /**
     * Sizes the dock's canvas in **device pixels**, with the **scale**
     * they were measured at -- what [`resize`](Self::resize) is to a def's
     * canvas.
     */
    resizeDock(width: number, height: number, scale: number): void;
    /**
     * Feeds one reply packet from the in-page engine (a streamed `/bus_stream.reply`, a
     * `/bus_tapStream.reply`, a `/buffer_query.reply`/`/buffer_getRange.reply`, a `/clock_query.reply`) into the host --
     * the inbound half of [`connect_page`](Self::connect_page), the same
     * dispatch the WS leg's `onmessage` uses.
     */
    server_reply(packet: Uint8Array): void;
    /**
     * Tells the host whether a canvas is in the viewport (a component's
     * `IntersectionObserver`).
     *
     * A hidden canvas is skipped on the tick and its buses leave the
     * `/bus_stream`/`/bus_tapStream` sets -- a document can hold fifty canvases with
     * three in view, and neither this host nor the server should be working
     * for the other forty-seven.
     */
    set_visible(def_id: number, visible: boolean): void;
}

/**
 * One outbound packet and the client of the page it is for
 * ([`GuiBridge::poll_for`]).
 */
export class Polled {
    private constructor();
    free(): void;
    [Symbol.dispose](): void;
    /**
     * The OSC packet.
     */
    readonly packet: Uint8Array;
    /**
     * The client it is for: `0` for every client of the page.
     */
    readonly peer: number;
}

/**
 * The frames a block of the engine is ([`apps_engine_process`]).
 */
export function apps_engine_block(): number;

/**
 * **The engine's sample clock**, read on the worklet's thread between its
 * blocks: what pairs with the context's own frame counter in a client's clock
 * anchor.
 */
export function apps_engine_clock(engine: number): number;

/**
 * **Where the engine's sample 0 stands, in Unix seconds** ([`EPOCH`]).
 */
export function apps_engine_epoch(): number;

/**
 * **The block written at [`apps_engine_input`] is what the next block of the
 * engine reads at its input.**
 */
export function apps_engine_feed(engine: number): void;

/**
 * **Where the page's worklet writes a block it was given**, interleaved,
 * `BLOCK_SIZE` frames of two channels, before it says so
 * ([`apps_engine_feed`]).
 */
export function apps_engine_input(engine: number): number;

/**
 * **What became of the input the page was asked for**: `channels` open, and
 * what is played along with the engine read `round_trip` seconds late; or a
 * negative count, refused.
 */
export function apps_engine_inputs(channels: number, round_trip: number): void;

/**
 * **The output the page was asked for**: at `rate`, `channels` wide, or why
 * there is none in `failed`.
 */
export function apps_engine_output(rate: number, channels: number, failed?: string | null): void;

/**
 * **One block of the engine**, processed on the worklet's thread: answers
 * where its interleaved samples are in the memory, `BLOCK_SIZE` frames of
 * `channels`, or 0 once the engine was closed, another taking its place.
 */
export function apps_engine_process(engine: number): number;

/**
 * **One def compiled, or not**, said by the page on its main thread: the
 * module's bytes and the compiler's JSON, or its error in `failed`.
 */
export function apps_faust_compiled(ticket: number, module: Uint8Array, json: string, failed?: string | null): void;

/**
 * **The suite's check of a page's files** (`clients/web/tests/apps.html`):
 * a thread makes a folder, writes a file, reads part of it back from where
 * it sought, asks which file it is with it open, lists, moves and removes,
 * through `clausters_core::platform::files` -- and the main thread is refused
 * one.
 */
export function apps_files_check(): void;

/**
 * What the files check did: 0, 1 or 2 ([`apps_files_check`]).
 */
export function apps_files_checked(): number;

/**
 * The step the files check failed at, and why.
 */
export function apps_files_failed(): string;

/**
 * The folder the check holds, or why it failed.
 */
export function apps_folder(): string;

/**
 * **The suite's check of a page's working folder**: a thread finds a folder
 * no tab holds, makes a working folder (`crate::host::workspace`), which
 * sweeps that one, leaves a folder no tab made and holds its own by a Web
 * Lock, and holds it until [`apps_folder_check_wake`] wakes it to let it go.
 */
export function apps_folder_check(): void;

/**
 * Wakes the folder check's thread to let its folder go.
 */
export function apps_folder_check_wake(): void;

/**
 * What the folder check did ([`apps_folder_check`]).
 */
export function apps_folder_checked(): number;

/**
 * **An application of host `host` has said something**: the page's call,
 * from the message the application's thread posted it
 * (`threads::wake`), and the host's effects taken on the loop.
 */
export function apps_said(host: number): void;

/**
 * **The suite's check of a page's threads** (`clients/web/tests/apps.html`):
 * spawns one that parks until [`apps_thread_check_wake`] wakes it from the
 * main thread, with what it did read by [`apps_thread_checked`].
 */
export function apps_thread_check(): void;

/**
 * Wakes the check's thread, telling it it was woken.
 */
export function apps_thread_check_wake(): void;

/**
 * What the check's thread did: 0, 1 or 2 ([`apps_thread_check`]).
 */
export function apps_thread_checked(): number;

/**
 * **Runs a thread's body on the worker that was made for it**: the page's
 * worker calls this once, with the pointer [`spawn`] handed it.
 */
export function apps_thread_run(body: number): void;

/**
 * The ordered boot packets of a persisted bundle, for the page to send to the
 * in-page engine: `synthdefs`/`graphdefs` are arrays of `Uint8Array` (each
 * file's bytes verbatim), `boot_json` the optional `boot.json` text,
 * `guidef_tree` the GuiDef tree JSON (its root `boot` messages run last).
 * Returns an array of `Uint8Array` packets ending in `/server_sync sync_id+1` -- the
 * page knows the bundle is up when `/server_sync.reply sync_id+1` comes back. The
 * ordering/encoding logic lives in the platform-agnostic `host::bundle`
 * module, natively unit-tested.
 */
export function bundle_boot_packets(synthdefs: Array<any>, graphdefs: Array<any>, boot_json: string | null | undefined, guidef_tree: string, sync_id: number): Array<any>;

/**
 * The wasm entry point: **one host instance**, and the page's event loop under
 * the first of them.
 *
 * The first call builds the loop and spawns the app on the browser's
 * animation-frame loop (returning immediately, nothing blocks the main
 * thread); every later call adds an instance to the app already running. A
 * page that calls this once -- which is every served page -- behaves exactly as
 * before and needs to know none of it.
 *
 * **Instances share nothing.** Each has its own widget-id space, its own
 * audio-server leg, its own canvases and its own streamed data, so two hosts
 * in one document are as independent as two documents -- no id range has to be
 * partitioned between them. What they do share is the event loop, because
 * winit allows a page exactly one (a second `EventLoop` is
 * `RecreationAttempt`, a panic inside the wasm), and the wasm module itself,
 * so the second instance costs neither a download nor a GPU device.
 *
 * Close one with [`GuiBridge::close`] when it outlives its purpose; a page
 * that keeps its host until it unloads need not.
 */
export function start(): GuiBridge;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput, memory?: WebAssembly.Memory, thread_stack_size?: number }} module - Passing `SyncInitInput` directly is deprecated.
 * @param {WebAssembly.Memory} memory - Deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput, memory?: WebAssembly.Memory, thread_stack_size?: number } | SyncInitInput, memory?: WebAssembly.Memory): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput>, memory?: WebAssembly.Memory, thread_stack_size?: number }} module_or_path - Passing `InitInput` directly is deprecated.
 * @param {WebAssembly.Memory} memory - Deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init (module_or_path?: { module_or_path: InitInput | Promise<InitInput>, memory?: WebAssembly.Memory, thread_stack_size?: number } | InitInput | Promise<InitInput>, memory?: WebAssembly.Memory): Promise<InitOutput>;
